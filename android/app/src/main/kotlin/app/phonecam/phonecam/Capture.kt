package app.phonecam.phonecam

import android.annotation.SuppressLint
import android.content.Context
import android.hardware.camera2.CameraCaptureSession
import android.hardware.camera2.CameraCharacteristics
import android.hardware.camera2.CameraConstrainedHighSpeedCaptureSession
import android.hardware.camera2.CameraDevice
import android.hardware.camera2.CameraManager
import android.hardware.camera2.CameraMetadata
import android.hardware.camera2.CaptureRequest
import android.hardware.camera2.TotalCaptureResult
import android.hardware.camera2.params.OutputConfiguration
import android.hardware.camera2.params.SessionConfiguration
import android.media.MediaCodec
import android.media.MediaCodecInfo
import android.media.MediaFormat
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.HandlerThread
import android.os.Process
import android.os.SystemClock
import android.util.Log
import android.util.Range
import android.util.Size
import android.view.Surface
import java.nio.ByteBuffer
import java.util.concurrent.ArrayBlockingQueue
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

const val TAG = "PhoneCam"

/** What [Camera] reports when the phone's camera software crashed. */
val CRASHES =
  listOf(CameraDevice.StateCallback.ERROR_CAMERA_DEVICE, CameraDevice.StateCallback.ERROR_CAMERA_SERVICE).map(::cameraError)

private fun cameraError(code: Int) = "camera error $code"

/** One way to run the camera. */
data class Mode(
  val size: Size,
  val fps: Int,
  val highSpeed: Boolean = false,
  val template: Int = CameraDevice.TEMPLATE_PREVIEW,
  val useCase: Long? = null,
  val hevc: Boolean = false,
  /** What the camera runs at. If that is more than [fps], the encoder skips the rest. */
  val sensorFps: Int = fps,
) {
  /** How the PC names it. */
  val label
    get() = "${size.width}x${size.height}@$fps"

  val mime
    get() = if (hevc) MediaFormat.MIMETYPE_VIDEO_HEVC else MediaFormat.MIMETYPE_VIDEO_AVC

  override fun toString(): String {
    val session = if (highSpeed) "high-speed" else if (template == CameraDevice.TEMPLATE_PREVIEW) "preview" else "record"
    val use = useCase?.let { " use-case $it" } ?: ""
    return "$label $session$use ${if (hevc) "HEVC" else "H.264"}"
  }
}

val Context.cameraManager
  get() = getSystemService(Context.CAMERA_SERVICE) as CameraManager

fun backCamera(manager: CameraManager): String =
  manager.cameraIdList.firstOrNull {
    manager.getCameraCharacteristics(it).get(CameraCharacteristics.LENS_FACING) == CameraMetadata.LENS_FACING_BACK
  } ?: manager.cameraIdList.first()

/** An opened camera with the two threads every capture uses. Open and close it off the main thread. */
class Camera(context: Context, val id: String, onLost: (String) -> Unit) : AutoCloseable {
  private val threads =
    listOf("camera", "encoder").map { HandlerThread(it, Process.THREAD_PRIORITY_URGENT_DISPLAY).apply { start() } }
  val handler = Handler(threads[0].looper)
  val encoderHandler = Handler(threads[1].looper)
  val chars = context.cameraManager.getCameraCharacteristics(id)
  val device: CameraDevice

  init {
    val answer = ArrayBlockingQueue<Any>(1)
    var over = false
    fun lost(camera: CameraDevice, why: String) {
      // A crash can end in two calls; the first one says why.
      if (over) return
      over = true
      if (!answer.offer(why)) onLost(why)
      camera.close()
    }
    try {
      @SuppressLint("MissingPermission") // the activity asks first
      context.cameraManager.openCamera(
        id,
        object : CameraDevice.StateCallback() {
          override fun onOpened(camera: CameraDevice) {
            answer.offer(camera)
          }

          override fun onDisconnected(camera: CameraDevice) = lost(camera, "another app took the camera")

          override fun onError(camera: CameraDevice, error: Int) = lost(camera, cameraError(error))
        },
        handler,
      )
      // Left in the queue, so a later loss finds it full and is reported.
      val deadline = SystemClock.elapsedRealtime() + 5000
      while (answer.isEmpty() && SystemClock.elapsedRealtime() < deadline) Thread.sleep(5)
      device =
        when (val a = answer.peek()) {
          is CameraDevice -> a
          null -> error("the camera didn't open")
          else -> error(a.toString())
        }
    } catch (e: Exception) {
      threads.forEach { it.quitSafely() }
      throw e
    }
  }

  override fun close() {
    device.close()
    threads.forEach { it.quitSafely() }
  }
}

/**
 * Runs the camera straight into the hardware encoder. [onFrame] gets every encoded frame on the
 * encoder thread: a direct buffer, its first byte, its size, its age in microseconds since the
 * start of exposure (or null if the phone's timestamps make no sense), and whether it is a keyframe.
 */
class Capture(
  private val camera: Camera,
  val mode: Mode,
  private var controls: Controls,
  onCaptured: ((TotalCaptureResult) -> Unit)? = null,
  onFrame: (ByteBuffer, Int, Int, Long?, Boolean) -> Unit,
) : AutoCloseable {
  private val codec = MediaCodec.createEncoderByType(mode.mime)
  private var input: Surface? = null
  private var session: CameraCaptureSession? = null
  private var request: CaptureRequest.Builder? = null
  private val onResult =
    object : CameraCaptureSession.CaptureCallback() {
      override fun onCaptureCompleted(s: CameraCaptureSession, r: CaptureRequest, result: TotalCaptureResult) {
        onCaptured?.invoke(result)
      }
    }
  private val closed = CountDownLatch(1)

  /** True once a frame arrived. */
  @Volatile
  var works = false
    private set

  init {
    try {
      startEncoder(onFrame)
      startCamera()
    } catch (e: Exception) {
      close()
      throw e
    }
  }

  private fun startEncoder(onFrame: (ByteBuffer, Int, Int, Long?, Boolean) -> Unit) {
    codec.setCallback(
      object : MediaCodec.Callback() {
        /** The stream's settings, needed in front of every keyframe. */
        private var config = ByteArray(0)
        private var joined = ByteBuffer.allocateDirect(0)

        override fun onInputBufferAvailable(codec: MediaCodec, index: Int) {}

        override fun onOutputBufferAvailable(codec: MediaCodec, index: Int, info: MediaCodec.BufferInfo) {
          try {
            val data = codec.getOutputBuffer(index)
            if (data != null && info.size > 0) deliver(data, info)
            codec.releaseOutputBuffer(index, false)
          } catch (e: IllegalStateException) {
            // A frame already on its way when stop() ran; its buffer is gone, nothing to free.
            Log.i(TAG, "late frame after stop: $e")
          }
        }

        private fun deliver(data: ByteBuffer, info: MediaCodec.BufferInfo) {
          data.limit(info.offset + info.size).position(info.offset)
          if (info.flags and MediaCodec.BUFFER_FLAG_CODEC_CONFIG != 0) {
            config = ByteArray(info.size).also(data::get)
            return
          }
          works = true
          val age = ageUs(info.presentationTimeUs)
          if (info.flags and MediaCodec.BUFFER_FLAG_KEY_FRAME == 0) {
            onFrame(data, info.offset, info.size, age, false)
            return
          }
          val size = config.size + info.size
          if (joined.capacity() < size) joined = ByteBuffer.allocateDirect(size * 2)
          joined.clear()
          joined.put(config).put(data)
          onFrame(joined, 0, size, age, true)
        }

        override fun onError(codec: MediaCodec, e: MediaCodec.CodecException) {
          Log.w(TAG, "encoder error", e)
        }

        override fun onOutputFormatChanged(codec: MediaCodec, format: MediaFormat) {}
      },
      camera.encoderHandler,
    )
    val cbr = MediaCodecInfo.EncoderCapabilities.BITRATE_MODE_CBR
    val abilities = codec.codecInfo.getCapabilitiesForType(mode.mime).encoderCapabilities
    val format =
      MediaFormat.createVideoFormat(mode.mime, mode.size.width, mode.size.height).apply {
        setInteger(MediaFormat.KEY_COLOR_FORMAT, MediaCodecInfo.CodecCapabilities.COLOR_FormatSurface)
        setInteger(MediaFormat.KEY_BIT_RATE, controls.mbps * 1_000_000)
        setInteger(MediaFormat.KEY_FRAME_RATE, mode.fps)
        setInteger(MediaFormat.KEY_OPERATING_RATE, mode.fps)
        if (mode.sensorFps > mode.fps) setFloat(MediaFormat.KEY_MAX_FPS_TO_ENCODER, mode.fps.toFloat())
        // Keyframes are big and slow to send, so they are made only when the PC asks.
        setInteger(MediaFormat.KEY_I_FRAME_INTERVAL, 3600)
        setInteger(MediaFormat.KEY_PRIORITY, 0) // real time
        setInteger(MediaFormat.KEY_LATENCY, 1)
        setInteger(MediaFormat.KEY_MAX_B_FRAMES, 0)
        if (abilities.isBitrateModeSupported(cbr)) setInteger(MediaFormat.KEY_BITRATE_MODE, cbr)
      }
    codec.configure(format, null, null, MediaCodec.CONFIGURE_FLAG_ENCODE)
    input = codec.createInputSurface()
    codec.start()
  }

  private fun startCamera() {
    val surface = input!!
    val builder =
      camera.device.createCaptureRequest(mode.template).apply {
        addTarget(surface)
        set(CaptureRequest.CONTROL_AE_TARGET_FPS_RANGE, Range(mode.sensorFps, mode.sensorFps))
        set(CaptureRequest.CONTROL_AF_MODE, autofocus())
        set(CaptureRequest.CONTROL_VIDEO_STABILIZATION_MODE, CameraMetadata.CONTROL_VIDEO_STABILIZATION_MODE_OFF)
        if (!mode.highSpeed) {
          set(CaptureRequest.NOISE_REDUCTION_MODE, CameraMetadata.NOISE_REDUCTION_MODE_FAST)
          set(CaptureRequest.EDGE_MODE, CameraMetadata.EDGE_MODE_FAST)
        }
      }
    request = builder
    adjust(builder)
    val output = OutputConfiguration(surface)
    if (Build.VERSION.SDK_INT >= 33 && mode.useCase != null) output.streamUseCase = mode.useCase
    val ready = ArrayBlockingQueue<Any>(1)
    camera.device.createCaptureSession(
      SessionConfiguration(
          if (mode.highSpeed) SessionConfiguration.SESSION_HIGH_SPEED else SessionConfiguration.SESSION_REGULAR,
          listOf(output),
          { camera.handler.post(it) },
          object : CameraCaptureSession.StateCallback() {
            override fun onConfigured(s: CameraCaptureSession) {
              ready.offer(s)
            }

            override fun onConfigureFailed(s: CameraCaptureSession) {
              ready.offer("not supported")
            }

            override fun onClosed(s: CameraCaptureSession) = closed.countDown()
          },
        )
        .apply { sessionParameters = builder.build() }
    )
    val active = ready.poll(5, TimeUnit.SECONDS) as? CameraCaptureSession ?: error("the camera refused this mode")
    session = active
    repeat()
    if (controls.lockFocus) holdFocus(true)
  }

  private fun repeat() {
    val (active, builder) = (session ?: return) to (request ?: return)
    if (active is CameraConstrainedHighSpeedCaptureSession) {
      active.setRepeatingBurst(active.createHighSpeedRequestList(builder.build()), onResult, camera.handler)
    } else {
      active.setRepeatingRequest(builder.build(), onResult, camera.handler)
    }
  }

  private fun adjust(builder: CaptureRequest.Builder) {
    val chars = camera.chars
    if (chars.get(CameraCharacteristics.FLASH_INFO_AVAILABLE) == true) {
      val torch = if (controls.torch) CameraMetadata.FLASH_MODE_TORCH else CameraMetadata.FLASH_MODE_OFF
      builder.set(CaptureRequest.FLASH_MODE, torch)
    }
    chars.get(CameraCharacteristics.CONTROL_AE_COMPENSATION_RANGE)?.let {
      builder.set(CaptureRequest.CONTROL_AE_EXPOSURE_COMPENSATION, it.clamp(controls.brightness))
    }
    if (Build.VERSION.SDK_INT >= 30) {
      val (from, to) = chars.zoomRange()
      builder.set(CaptureRequest.CONTROL_ZOOM_RATIO, controls.zoom.coerceIn(from, to))
    }
    // White balance is held too, or the colours would still drift.
    builder.set(CaptureRequest.CONTROL_AE_LOCK, controls.lockExposure)
    builder.set(CaptureRequest.CONTROL_AWB_LOCK, controls.lockExposure)
  }

  /** In video autofocus, a trigger holds the focus where it is until it is cancelled. */
  // ponytail: ignored in high-speed sessions, which only accept bursts.
  private fun holdFocus(on: Boolean) {
    val (active, builder) = (session ?: return) to (request ?: return)
    if (mode.highSpeed || autofocus() == CameraMetadata.CONTROL_AF_MODE_OFF) return
    val trigger = if (on) CameraMetadata.CONTROL_AF_TRIGGER_START else CameraMetadata.CONTROL_AF_TRIGGER_CANCEL
    builder.set(CaptureRequest.CONTROL_AF_TRIGGER, trigger)
    active.capture(builder.build(), onResult, camera.handler)
    builder.set(CaptureRequest.CONTROL_AF_TRIGGER, CameraMetadata.CONTROL_AF_TRIGGER_IDLE)
  }

  /** Changes everything that needs no restart; see [Controls.restarts]. */
  fun update(wanted: Controls) {
    val old = controls
    if (wanted == old) return
    controls = wanted
    if (wanted.mbps != old.mbps) {
      codec.setParameters(Bundle().apply { putInt(MediaCodec.PARAMETER_KEY_VIDEO_BITRATE, wanted.mbps * 1_000_000) })
    }
    request?.let(::adjust)
    repeat()
    if (wanted.lockFocus != old.lockFocus) holdFocus(wanted.lockFocus)
  }

  private fun autofocus(): Int {
    val offered = camera.chars.get(CameraCharacteristics.CONTROL_AF_AVAILABLE_MODES) ?: IntArray(0)
    val video = CameraMetadata.CONTROL_AF_MODE_CONTINUOUS_VIDEO
    return if (video in offered) video else CameraMetadata.CONTROL_AF_MODE_OFF
  }

  fun requestKeyframe() {
    codec.setParameters(Bundle().apply { putInt(MediaCodec.PARAMETER_KEY_REQUEST_SYNC_FRAME, 0) })
  }

  override fun close() {
    runCatching { session?.stopRepeating() }
    runCatching { session?.close() }
    if (session != null) closed.await(2, TimeUnit.SECONDS)
    runCatching { codec.stop() }
    codec.release()
    input?.release()
  }
}

/**
 * Phones stamp encoded frames with either of two clocks: one stops while the phone sleeps, the
 * other doesn't. The wrong one gives a negative or absurdly long age.
 */
private fun ageUs(stampUs: Long): Long? =
  longArrayOf(System.nanoTime(), SystemClock.elapsedRealtimeNanos())
    .map { it / 1000 - stampUs }
    .firstOrNull { it in 0..1_000_000 }
