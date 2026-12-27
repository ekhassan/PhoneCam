package app.phonecam.phonecam

import android.annotation.SuppressLint
import android.content.Context
import android.graphics.ImageFormat
import android.hardware.camera2.CameraCaptureSession
import android.hardware.camera2.CameraDevice
import android.hardware.camera2.CameraMetadata
import android.hardware.camera2.CaptureRequest
import android.hardware.camera2.params.OutputConfiguration
import android.hardware.camera2.params.SessionConfiguration
import android.media.ImageReader
import android.os.Handler
import android.os.HandlerThread
import android.view.SurfaceHolder
import android.view.SurfaceView
import com.google.zxing.BarcodeFormat
import com.google.zxing.BinaryBitmap
import com.google.zxing.DecodeHintType
import com.google.zxing.PlanarYUVLuminanceSource
import com.google.zxing.ReaderException
import com.google.zxing.common.HybridBinarizer
import com.google.zxing.qrcode.QRCodeReader

/** Shows the camera and reports every QR code it reads, on a background thread. */
@SuppressLint("ViewConstructor")
class QrScanner(context: Context, private val onError: (String) -> Unit, private val onText: (String) -> Unit) :
  SurfaceView(context), SurfaceHolder.Callback {
  private var thread: HandlerThread? = null
  private var camera: CameraDevice? = null
  private var reader: ImageReader? = null

  init {
    contentDescription = "Camera view for the QR code"
    holder.setFixedSize(WIDTH, HEIGHT)
    holder.addCallback(this)
  }

  // Fills the screen; what doesn't fit runs over the edges. The camera's picture is turned on a
  // phone held upright, so width and height swap.
  override fun onMeasure(widthSpec: Int, heightSpec: Int) {
    val (width, height) = MeasureSpec.getSize(widthSpec) to MeasureSpec.getSize(heightSpec)
    val portrait = resources.configuration.orientation == android.content.res.Configuration.ORIENTATION_PORTRAIT
    val (w, h) = if (portrait) HEIGHT to WIDTH else WIDTH to HEIGHT
    val scale = maxOf(width.toFloat() / w, height.toFloat() / h)
    setMeasuredDimension((w * scale).toInt(), (h * scale).toInt())
  }

  @SuppressLint("MissingPermission") // the activity asks first
  override fun surfaceCreated(holder: SurfaceHolder) {
    val worker = HandlerThread("qr").also { it.start() }
    thread = worker
    val handler = Handler(worker.looper)
    val images = ImageReader.newInstance(WIDTH, HEIGHT, ImageFormat.YUV_420_888, 2)
    reader = images
    images.setOnImageAvailableListener({ it.acquireLatestImage()?.use { image -> read(image)?.let(onText) } }, handler)
    val manager = context.cameraManager
    try {
      manager.openCamera(
        backCamera(manager),
        object : CameraDevice.StateCallback() {
          override fun onOpened(device: CameraDevice) {
            camera = device
            runCatching { show(device, images, handler) }.onFailure { onError("The camera didn't start: ${it.message}") }
          }

          override fun onDisconnected(device: CameraDevice) = device.close()

          override fun onError(device: CameraDevice, error: Int) {
            device.close()
            onError("The camera stopped (error $error).")
          }
        },
        handler,
      )
    } catch (e: Exception) {
      onError("The camera didn't open: ${e.message}")
    }
  }

  private fun show(device: CameraDevice, images: ImageReader, handler: Handler) {
    val surfaces = listOf(holder.surface, images.surface)
    device.createCaptureSession(
      SessionConfiguration(
        SessionConfiguration.SESSION_REGULAR,
        surfaces.map(::OutputConfiguration),
        { handler.post(it) },
        object : CameraCaptureSession.StateCallback() {
          override fun onConfigured(session: CameraCaptureSession) {
            val request =
              device.createCaptureRequest(CameraDevice.TEMPLATE_PREVIEW).apply {
                surfaces.forEach(::addTarget)
                set(CaptureRequest.CONTROL_AF_MODE, CameraMetadata.CONTROL_AF_MODE_CONTINUOUS_PICTURE)
              }
            runCatching { session.setRepeatingRequest(request.build(), null, handler) } // may be closing already
          }

          override fun onConfigureFailed(session: CameraCaptureSession) = onError("The camera refused to start.")
        },
      )
    )
  }

  private fun read(image: android.media.Image): String? {
    val plane = image.planes[0]
    val bytes = ByteArray(plane.buffer.remaining()).also(plane.buffer::get)
    val rows = bytes.size / plane.rowStride
    if (rows == 0) return null
    val source = PlanarYUVLuminanceSource(bytes, plane.rowStride, rows, 0, 0, minOf(image.width, plane.rowStride), rows, false)
    // The console draws light on dark or dark on light, depending on its colours.
    for (picture in listOf(source, source.invert())) {
      try {
        return QRCodeReader().decode(BinaryBitmap(HybridBinarizer(picture)), HINTS).text
      } catch (_: ReaderException) {}
    }
    return null
  }

  override fun surfaceDestroyed(holder: SurfaceHolder) {
    camera?.close()
    camera = null
    thread?.quitSafely()
    reader?.close()
  }

  override fun surfaceChanged(holder: SurfaceHolder, format: Int, width: Int, height: Int) {}

  private companion object {
    const val WIDTH = 1280
    const val HEIGHT = 720
    val HINTS = mapOf(DecodeHintType.TRY_HARDER to true, DecodeHintType.POSSIBLE_FORMATS to listOf(BarcodeFormat.QR_CODE))
  }
}
