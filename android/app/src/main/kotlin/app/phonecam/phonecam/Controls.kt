package app.phonecam.phonecam

import android.content.Context
import android.hardware.camera2.CameraCharacteristics
import android.hardware.camera2.CameraDevice
import android.hardware.camera2.CameraMetadata
import android.media.MediaCodecList
import android.media.MediaFormat
import android.os.Build
import android.provider.Settings
import android.util.Size

/**
 * What the PC asks for, as `name=value` lines; desktop/src/settings.rs writes them. Anything missing or
 * damaged keeps its default, and [Capture] limits every number to what the camera offers.
 */
data class Controls(
  val camera: String = "",
  /** "1280x720@30", or anything else for this phone's fastest mode. */
  val size: String = "auto",
  val hevc: Boolean = false,
  val mbps: Int = 8,
  val torch: Boolean = false,
  val zoom: Float = 1f,
  val brightness: Int = 0,
  val lockFocus: Boolean = false,
  val lockExposure: Boolean = false,
) {
  /** True if the camera or the encoder has to start again to get from [old] to this. */
  fun restarts(old: Controls) = camera != old.camera || size != old.size || hevc != old.hevc

  companion object {
    fun parse(text: String): Controls {
      val v = text.lines().associate { it.substringBefore('=') to it.substringAfter('=', "") }
      return Controls(
        v["camera"].orEmpty(),
        v["size"].orEmpty(),
        v["hevc"] == "1",
        (v["mbps"]?.toIntOrNull() ?: 8).coerceIn(1, 50),
        v["torch"] == "1",
        v["zoom"]?.toFloatOrNull()?.takeIf { it.isFinite() } ?: 1f,
        v["brightness"]?.toIntOrNull() ?: 0,
        v["lock_focus"] == "1",
        v["lock_exposure"] == "1",
      )
    }
  }
}

/** The fastest mode [LatencyTuner] found, kept between runs. */
class FastestMode(private val context: Context) {
  private val prefs = context.getSharedPreferences("fastest", Context.MODE_PRIVATE)

  val known
    get() = prefs.contains("fps")

  fun save(mode: Mode) =
    prefs
      .edit()
      .putInt("width", mode.size.width)
      .putInt("height", mode.size.height)
      .putInt("fps", mode.fps)
      .putInt("template", mode.template)
      .putLong("useCase", mode.useCase ?: -1)
      .putBoolean("highSpeed", mode.highSpeed)
      .putInt("sensorFps", mode.sensorFps)
      .apply()

  private fun load(): Mode? {
    if (!known) return null
    val fps = prefs.getInt("fps", 0)
    return Mode(
      Size(prefs.getInt("width", 0), prefs.getInt("height", 0)),
      fps,
      prefs.getBoolean("highSpeed", false),
      prefs.getInt("template", CameraDevice.TEMPLATE_PREVIEW),
      prefs.getLong("useCase", -1).takeIf { it >= 0 },
      sensorFps = prefs.getInt("sensorFps", fps),
    )
  }

  /** The mode to use for [wanted] on the camera [id]. */
  fun pick(id: String, wanted: Controls): Mode {
    val offered = LatencyTuner.modes(context, id)
    val tuned = load()
    val fitting =
      offered.filter { it.label == wanted.size }.ifEmpty {
        // Only the back camera was measured. For the others, more frames are the best guess.
        if (tuned in offered && id == backCamera(context.cameraManager)) listOfNotNull(tuned)
        else {
          val usual = offered.filter { it.size.height == 720 && it.fps <= 60 }
          usual.filter { it.fps == usual.maxOf(Mode::fps) }
        }
      }
    // The same size can run in several ways; prefer the way that was fastest.
    val mode = fitting.firstOrNull { it.template == tuned?.template && it.useCase == tuned.useCase }
    return (mode ?: fitting.firstOrNull() ?: offered.firstOrNull() ?: error("this camera has no 720p or 1080p mode"))
      .copy(hevc = wanted.hevc && hasHevc)
  }
}

/**
 * Some phones list high-speed modes that crash the camera (Galaxy A57, back camera). The slowest one
 * that crashed is remembered, and nothing from there up is tried again until the phone gets an update.
 */
class CrashedModes(context: Context) {
  private val prefs = context.getSharedPreferences("crashed", Context.MODE_PRIVATE)

  private fun name(id: String) = "${Build.VERSION.INCREMENTAL} $id"

  fun has(id: String, mode: Mode) = mode.highSpeed && mode.sensorFps >= prefs.getInt(name(id), Int.MAX_VALUE)

  /** To call when a camera was lost. Returns true if [mode] was to blame. */
  fun blame(id: String, mode: Mode, why: String, worked: Boolean): Boolean {
    if (worked || !mode.highSpeed || why !in CRASHES) return false
    if (!has(id, mode)) prefs.edit().putInt(name(id), mode.sensorFps).apply()
    return true
  }

  companion object {
    /** How long the phone needs to start its camera software again. */
    const val RESTART_MS = 2000L
  }
}

val hasHevc: Boolean by lazy {
  MediaCodecList(MediaCodecList.REGULAR_CODECS).codecInfos.any { codec ->
    codec.isEncoder && codec.isHardwareAccelerated && MediaFormat.MIMETYPE_VIDEO_HEVC in codec.supportedTypes
  }
}

fun CameraCharacteristics.zoomRange(): Pair<Float, Float> {
  val range = if (Build.VERSION.SDK_INT >= 30) get(CameraCharacteristics.CONTROL_ZOOM_RATIO_RANGE) else null
  return if (range == null) 1f to 1f else range.lower to range.upper
}

/**
 * Describes this phone's cameras to the PC, one line each:
 * `camera=id;name;torch;zoom from;zoom to;brightness from;brightness to;modes`.
 */
fun describeCameras(context: Context): String {
  val manager = context.cameraManager
  /** How wide the first lens on each side sees; the others are named after how they compare. */
  val first = mutableMapOf<String, Float?>()
  val names = mutableSetOf<String>()
  val given = Settings.Global.getString(context.contentResolver, Settings.Global.DEVICE_NAME)
  val name = given.orEmpty().ifBlank { Build.MODEL }.replace(Regex("[\\r\\n]"), " ").take(60)
  val lines = mutableListOf("phone=$name", "hevc=${if (hasHevc) 1 else 0}")
  for (id in manager.cameraIdList) {
    val chars = manager.getCameraCharacteristics(id)
    val modes = LatencyTuner.modes(context, id).map { it.label }.distinct()
    if (modes.isEmpty()) continue // depth sensors and the like
    val side =
      when (chars.get(CameraCharacteristics.LENS_FACING)) {
        CameraMetadata.LENS_FACING_FRONT -> "Front camera"
        CameraMetadata.LENS_FACING_BACK -> "Back camera"
        else -> "Other camera"
      }
    val view = chars.viewWidth()
    val main = first[side]
    var name = side
    if (side !in first) first[side] = view
    else if (main != null && view != null) name = "$side %.1fx".format(java.util.Locale.ROOT, main / view)
    if (!names.add(name)) name = "$name ($id)".also(names::add)
    val torch = if (chars.get(CameraCharacteristics.FLASH_INFO_AVAILABLE) == true) 1 else 0
    val zoom = chars.zoomRange()
    val brightness = chars.get(CameraCharacteristics.CONTROL_AE_COMPENSATION_RANGE)
    lines +=
      "camera=$id;$name;$torch;${zoom.first};${zoom.second};${brightness?.lower ?: 0};${brightness?.upper ?: 0};" +
        modes.joinToString(",")
  }
  return lines.joinToString("\n")
}

/** How wide the lens sees, as sensor width over focal length. */
private fun CameraCharacteristics.viewWidth(): Float? {
  val sensor = get(CameraCharacteristics.SENSOR_INFO_PHYSICAL_SIZE)?.width ?: return null
  val focal = get(CameraCharacteristics.LENS_INFO_AVAILABLE_FOCAL_LENGTHS)?.firstOrNull() ?: return null
  return if (sensor > 0 && focal > 0) sensor / focal else null
}
