package app.phonecam.phonecam

import android.content.Context
import android.hardware.camera2.CameraCharacteristics
import android.hardware.camera2.CameraDevice
import android.hardware.camera2.CameraMetadata
import android.hardware.camera2.CaptureResult
import android.media.MediaCodec
import android.os.Build
import android.os.PowerManager
import android.os.SystemClock
import android.util.Log
import android.util.Size
import java.io.File
import java.util.concurrent.ConcurrentLinkedQueue
import kotlin.math.min

/** Delays in milliseconds from the start of a frame's exposure. */
data class Measured(
  val mode: Mode,
  val fps: Double,
  /** Until the camera reported the frame finished. */
  val camera: Percentiles?,
  /** Until the encoded frame was ready to send: the number that counts. */
  val encoded: Percentiles,
  val exposureMs: Double,
)

data class Percentiles(val p50: Double, val p95: Double, val max: Double) {
  override fun toString() = "%.1f / %.1f / %.1f".format(p50, p95, max)

  companion object {
    fun of(values: Collection<Double>): Percentiles? {
      if (values.isEmpty()) return null
      val s = values.sorted()
      return Percentiles(s[(s.size - 1) / 2], s[((s.size - 1) * 0.95).toInt()], s.last())
    }
  }
}

/**
 * Tries every camera mode that could be the fastest on this phone and measures the delay
 * from light to encoded frame. Blocks; call it from a worker thread with the camera
 * permission granted. [stop] is asked all the time; [onTest] hears which test starts, of how many.
 */
class LatencyTuner(
  private val context: Context,
  private val stop: () -> Boolean,
  private val onTest: (Int, Int, Mode) -> Unit,
) {
  private class Stopped : Exception()

  /** The long test. Returns the fastest mode's result, or null if it was stopped or no mode worked. */
  fun run(): Measured? {
    var fastest: Measured? = null
    val report = StringBuilder()
    fun line(text: String) {
      Log.i(TAG, text)
      report.appendLine(text)
    }
    try {
      Camera(context, backCamera(context.cameraManager)) { line("Camera lost: $it") }.use { camera ->
        val chars = camera.chars
        line("${Build.MANUFACTURER} ${Build.MODEL}, Android ${Build.VERSION.RELEASE}, camera ${camera.id}")
        line(
          "level ${chars.get(CameraCharacteristics.INFO_SUPPORTED_HARDWARE_LEVEL)}, " +
            "pipeline depth ${chars.get(CameraCharacteristics.REQUEST_PIPELINE_MAX_DEPTH)}, " +
            "timestamps ${chars.get(CameraCharacteristics.SENSOR_INFO_TIMESTAMP_SOURCE)}, " +
            "fps ranges ${chars.get(CameraCharacteristics.CONTROL_AE_AVAILABLE_TARGET_FPS_RANGES)?.joinToString()}"
        )
        line("median / 95th percentile / worst, ms")
        val results = mutableListOf<Measured>()
        val modes = modes(chars)
        var test = 0
        fun measure(mode: Mode, seconds: Double): Measured? {
          onTest(++test, modes.size + BEST + 1, mode)
          return try {
            measure(camera, mode, seconds).also {
              line("$mode: encoded ${it.encoded}, camera ${it.camera}, %.0f fps, exposure %.1f".format(it.fps, it.exposureMs))
            }
          } catch (e: Stopped) {
            throw e
          } catch (e: Exception) {
            line("$mode: failed, ${e.message ?: e.javaClass.simpleName}")
            null
          }
        }

        for (mode in modes) measure(mode, 2.0)?.let(results::add)
        // The quick pass has few samples, so the best three get a longer run.
        line("-- best three, 10 s each")
        val best = results.sortedBy { it.encoded.p95 }.take(BEST).mapNotNull { measure(it.mode, 10.0) }.minByOrNull { it.encoded.p95 }
        if (best != null) {
          fastest = best
          measure(best.mode.copy(hevc = true), 5.0)
          line("FASTEST: ${best.mode}, 95th percentile %.1f ms".format(best.encoded.p95))
        } else {
          line("No camera mode worked.")
        }
      }
      val heat = (context.getSystemService(Context.POWER_SERVICE) as PowerManager).currentThermalStatus
      line("heat level at the end: $heat (0 is normal)")
    } catch (_: Stopped) {
      return null
    } catch (e: Exception) {
      Log.e(TAG, "test failed", e)
      line("Test failed: ${e.message ?: e.javaClass.simpleName}")
    }
    context.getExternalFilesDir(null)?.let { File(it, "latency.txt").writeText(report.toString()) }
    return fastest
  }

  /** Only the short pass, for the first start: about 3 seconds per mode. */
  fun quick(): Mode? =
    Camera(context, backCamera(context.cameraManager)) { Log.w(TAG, "camera lost: $it") }.use { camera ->
      val modes = modes(camera.chars)
      modes
        .mapIndexedNotNull { i, mode ->
          if (stop()) return@mapIndexedNotNull null
          onTest(i + 1, modes.size, mode)
          runCatching { measure(camera, mode, 2.0) }.getOrNull()
        }
        .onEach { Log.i(TAG, "${it.mode}: encoded ${it.encoded}") }
        .minByOrNull { it.encoded.p95 }
        ?.mode
    }

  private fun measure(camera: Camera, mode: Mode, seconds: Double): Measured {
    val encoded = ConcurrentLinkedQueue<Double>()
    val finished = ConcurrentLinkedQueue<Double>()
    val exposures = ConcurrentLinkedQueue<Double>()
    val realtime =
      camera.chars.get(CameraCharacteristics.SENSOR_INFO_TIMESTAMP_SOURCE) ==
        CameraMetadata.SENSOR_INFO_TIMESTAMP_SOURCE_REALTIME
    Capture(
        camera,
        mode,
        Controls(mbps = 12),
        onCaptured = { result ->
          val now = if (realtime) SystemClock.elapsedRealtimeNanos() else System.nanoTime()
          result.get(CaptureResult.SENSOR_TIMESTAMP)?.let { finished.add((now - it) / 1e6) }
          result.get(CaptureResult.SENSOR_EXPOSURE_TIME)?.let { exposures.add(it / 1e6) }
        },
      ) { _, _, _, ageUs, _ ->
        ageUs?.let { encoded.add(it / 1e3) }
      }
      .use {
        pause(SETTLE_MS)
        listOf(encoded, finished, exposures).forEach { it.clear() }
        pause((seconds * 1000).toLong())
        return Measured(
          mode,
          encoded.size / seconds,
          Percentiles.of(finished),
          Percentiles.of(encoded) ?: error("no frames arrived"),
          exposures.average(),
        )
      }
  }

  private fun pause(ms: Long) {
    val end = SystemClock.elapsedRealtime() + ms
    while (true) {
      if (stop()) throw Stopped()
      val left = end - SystemClock.elapsedRealtime()
      if (left <= 0) return
      Thread.sleep(min(left, 100))
    }
  }

  companion object {
    private const val SETTLE_MS = 800L
    /** How many modes get the longer second test. */
    private const val BEST = 3
    private val SIZES = listOf(Size(1280, 720), Size(1920, 1080))

    /** Every mode worth trying, 720p first. */
    fun modes(chars: CameraCharacteristics): List<Mode> {
      val map = chars.get(CameraCharacteristics.SCALER_STREAM_CONFIGURATION_MAP) ?: return emptyList()
      val ranges = chars.get(CameraCharacteristics.CONTROL_AE_AVAILABLE_TARGET_FPS_RANGES).orEmpty()
      val available = map.getOutputSizes(MediaCodec::class.java).orEmpty()
      val useCases =
        if (Build.VERSION.SDK_INT >= 33) {
          val offered = chars.get(CameraCharacteristics.SCALER_AVAILABLE_STREAM_USE_CASES) ?: LongArray(0)
          listOf(
              CameraMetadata.SCALER_AVAILABLE_STREAM_USE_CASES_PREVIEW.toLong(),
              CameraMetadata.SCALER_AVAILABLE_STREAM_USE_CASES_VIDEO_CALL.toLong(),
            )
            .filter { it in offered }
        } else emptyList()
      val out = mutableListOf<Mode>()
      for (size in SIZES) {
        if (size in available) {
          val shortest = map.getOutputMinFrameDuration(MediaCodec::class.java, size)
          for (fps in listOf(30, 60)) {
            val fits = ranges.any { it.lower == fps && it.upper == fps }
            if (!fits || shortest > 1_050_000_000L / fps) continue
            out += Mode(size, fps)
            out += Mode(size, fps, template = CameraDevice.TEMPLATE_RECORD)
            useCases.forEach { out += Mode(size, fps, useCase = it) }
          }
        }
        if (size in map.highSpeedVideoSizes.orEmpty()) {
          map.getHighSpeedVideoFpsRangesFor(size)
            .filter { it.lower == it.upper && it.upper in 60..240 }
            .forEach { out += Mode(size, it.upper, highSpeed = true) }
        }
      }
      return out
    }
  }
}
