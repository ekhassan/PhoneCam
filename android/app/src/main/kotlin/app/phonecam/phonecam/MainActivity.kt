package app.phonecam.phonecam

import android.Manifest
import android.app.Activity
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.wifi.WifiManager
import android.net.Uri
import android.os.Bundle
import android.provider.Settings
import android.util.Log
import android.view.WindowManager
import app.phonecam.phonecam.Choice.Kind.BARE
import app.phonecam.phonecam.Choice.Kind.MAIN
import app.phonecam.phonecam.Choice.Kind.PLAIN
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicReference
import kotlin.math.roundToInt

/**
 * The whole app: pair once, then stream whenever the PC asks, while this screen is open.
 * Nothing on it moves during streaming, because on slow phones screen updates delay the video.
 */
class MainActivity : Activity() {
  private lateinit var screen: Screen
  private var scanner: QrScanner? = null
  private var afterPermission: (() -> Unit)? = null
  private var wifiLock: WifiManager.WifiLock? = null

  /** The camera and the link are used by one job at a time, always on this thread. */
  private val worker = Executors.newSingleThreadExecutor()
  private var job: Job? = null

  private class Job {
    @Volatile var stop = false
    @Volatile var skip = false
  }

  private val prefs
    get() = getSharedPreferences("pairing", MODE_PRIVATE)

  override fun onCreate(state: Bundle?) {
    super.onCreate(state)
    window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
    screen = Screen(this, window)
    setContentView(screen)
    onNewIntent(intent)
  }

  /** Lets test scripts pair without a camera. Not in release builds: any app can send an intent. */
  override fun onNewIntent(intent: Intent) {
    super.onNewIntent(intent)
    if (BuildConfig.DEBUG) intent.getStringExtra("key")?.let(::paired)
  }

  override fun onStart() {
    super.onStart()
    val wifi = applicationContext.getSystemService(Context.WIFI_SERVICE) as WifiManager
    wifiLock = wifi.createWifiLock(WifiManager.WIFI_MODE_FULL_LOW_LATENCY, "phonecam").apply { acquire() }
    if (scanner == null) listen()
  }

  override fun onStop() {
    end()
    wifiLock?.release()
    super.onStop()
  }

  override fun onDestroy() {
    worker.shutdown()
    super.onDestroy()
  }

  /** Shows a job's page, unless the job has ended by then. */
  private fun show(job: Job, page: Page) = runOnUiThread { if (this.job === job) screen.show(page) }

  /** Ends the current job. The next one waits for it to let go of the camera. */
  private fun end() {
    job?.stop = true
    job = null
    dim(false)
  }

  private fun begin(work: (Job) -> Unit) {
    end()
    val next = Job()
    job = next
    worker.execute { if (!next.stop) work(next) }
  }

  private fun dim(on: Boolean) = runOnUiThread {
    window.attributes = window.attributes.apply {
      screenBrightness = if (on) 0.05f else WindowManager.LayoutParams.BRIGHTNESS_OVERRIDE_NONE
    }
  }

  private fun withCamera(next: () -> Unit) {
    if (checkSelfPermission(Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED) return next()
    afterPermission = next
    requestPermissions(arrayOf(Manifest.permission.CAMERA), 1)
  }

  override fun onRequestPermissionsResult(code: Int, permissions: Array<String>, results: IntArray) {
    val next = afterPermission
    afterPermission = null
    if (results.firstOrNull() == PackageManager.PERMISSION_GRANTED) next?.invoke()
    else screen.show(notAllowed())
  }

  private fun notAllowed() =
    Page(
      Skin.ASK,
      Art.CAUTION,
      "Camera not allowed",
      "PhoneCam needs it to send a picture. It goes to your PC and nowhere else.",
      listOf(
        Choice("Allow the camera", MAIN) {
          // After a second no, Android doesn't ask again; then only its settings can allow it.
          if (shouldShowRequestPermissionRationale(Manifest.permission.CAMERA)) withCamera(::listen)
          else startActivity(Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", packageName, null)))
        }
      ),
    )

  // Pairing

  private fun scan() = withCamera {
    end()
    val view =
      QrScanner(this, { runOnUiThread { if (scanner != null) scanFailed(it) } }) { text ->
        runOnUiThread { if (scanner != null) read(text) }
      }
    scanner = view
    // The scanner frees the camera when its view goes away; `worker` retries if that takes a moment.
    screen.film(view)
    screen.show(Page(Skin.SCAN, Art.AIM, "Point at the code", choices = listOf(Choice("Cancel", PLAIN, run = ::stopScan))))
  }

  private fun scanFailed(why: String) {
    Log.w(TAG, why)
    screen.film(null)
    scanner = null
    screen.show(stopped(::scan))
  }

  private fun read(code: String) {
    val hex = code.removePrefix(PREFIX)
    if (hex != code && parse(hex) != null) paired(hex)
    else screen.warn("That code isn't from PhoneCam. Scan the one in the PC app.")
  }

  private fun paired(hex: String) {
    if (parse(hex) == null) return
    prefs.edit().putString("key", hex).apply()
    stopScan()
  }

  private fun stopScan() {
    screen.film(null)
    scanner = null
    listen()
  }

  private fun parse(hex: String): ByteArray? {
    if (hex.length != 64) return null
    return ByteArray(32) { i -> (hex.substring(2 * i, 2 * i + 2).toIntOrNull(16) ?: return null).toByte() }
  }

  // Streaming

  private fun listen() {
    val key = prefs.getString("key", null)?.let(::parse)
    if (key == null) {
      end()
      val pair = Choice("Pair with a PC", MAIN, R.drawable.scan, ::scan)
      val privacy = Choice("Privacy", BARE) { runCatching { startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(PRIVACY))) } }
      screen.show(Page(Skin.PAIR, Art.OFF, "Pair with your PC", "Start PhoneCam on your PC. It shows a code.", listOf(pair, privacy)))
      return
    }
    screen.show(ready())
    withCamera { begin { stream(it, key) } }
  }

  private fun ready() =
    Page(
      Skin.READY,
      Art.READY,
      "Ready",
      "Start PhoneCam on your PC. Same Wi-Fi, or a cable with USB tethering.",
      listOf(
        Choice("Pair with another PC", PLAIN, run = ::scan),
        Choice("Measure the camera", BARE) { withCamera(::measure) },
      ),
    )

  private fun stopped(again: () -> Unit) =
    Page(
      Skin.STOP,
      Art.ERROR,
      STOPPED,
      "Another app may be using it. Close it, then try again.",
      listOf(Choice("Try again", MAIN, run = again)),
    )

  private fun name(mode: Mode) = "${mode.size.height}p, ${mode.fps} fps"

  private fun stream(job: Job, key: ByteArray) {
    val fastest = FastestMode(this)
    if (!fastest.known) {
      val skip = listOf(Choice("Skip", BARE) { job.skip = true })
      val tuner =
        LatencyTuner(applicationContext, { job.stop || job.skip }) { test, of, _ ->
          val text = "Mode $test of $of. This takes up to a minute, only once."
          show(job, Page(Skin.WORK, Art.STEP, "Finding your fastest mode", text, skip, (test - 1f) / of))
        }
      runCatching { retry { tuner.quick() } }
        .onSuccess { if (it != null && !job.stop) fastest.save(it) }
        .onFailure { Log.w(TAG, "no fastest mode", it) } // streaming then uses a good guess
      if (job.stop) return
    }
    if (!Core.open(key)) {
      val again = listOf(Choice("Try again", MAIN, run = ::listen))
      val text = "Close other phone camera apps, then try again."
      return show(job, Page(Skin.STOP, Art.ERROR, "Another app is in the way", text, again))
    }
    show(job, ready())
    val lost = AtomicReference<String>()
    var camera: Camera? = null
    var capture: Capture? = null
    var used = Controls()
    val cameras = describeCameras(this)
    fun tell(now: String, error: String = "") = Core.info("$cameras\nnow=$now\nerror=$error".toByteArray())
    tell("")
    fun stopCamera() {
      capture?.close()
      capture = null
      camera?.close()
      camera = null
      dim(false)
    }
    fun start(wanted: Controls) {
      capture?.close()
      capture = null
      val id = wanted.camera.takeIf { it in cameraManager.cameraIdList } ?: backCamera(cameraManager)
      if (camera?.id != id) {
        camera?.close()
        camera = null
        camera = retry { Camera(this, id, lost::set) }
      }
      val opened = camera!!
      val mode = fastest.pick(opened.chars, wanted)
      capture = Capture(opened, mode, wanted) { buffer, offset, size, age, isKey ->
        Core.send(buffer, offset, size, age ?: 0, isKey, mode.hevc)
      }
      Log.i(TAG, "streaming $mode from camera $id")
      show(job, Page(Skin.SEND, Art.ON, "Sending", "${name(mode)}. Keep this screen open."))
      dim(true)
    }
    fun change(wanted: Controls) {
      val running = capture
      if (running != null && !wanted.restarts(used)) {
        running.update(wanted)
        used = wanted
        return
      }
      used = wanted
      try {
        start(wanted)
        tell(capture!!.mode.toString())
      } catch (e: Exception) {
        // Better a picture in the usual mode than none.
        Log.w(TAG, "refused $wanted", e)
        start(wanted.copy(size = "auto", hevc = false))
        tell(capture!!.mode.toString(), "The camera refused ${wanted.size}${if (wanted.hevc) " HEVC" else ""}.")
      }
    }
    try {
      while (!job.stop) {
        when (Core.event()) {
          Core.CONNECTED -> capture?.requestKeyframe() // otherwise the PC's settings start the camera
          Core.CONTROLS -> change(Controls.parse(Core.controls().decodeToString()))
          Core.DISCONNECTED -> {
            stopCamera()
            tell("")
            show(job, ready())
          }
          Core.KEYFRAME -> capture?.requestKeyframe()
        }
        lost.get()?.let { error(it) }
      }
    } catch (e: Exception) {
      Log.w(TAG, "streaming stopped", e)
      show(job, stopped(::listen))
      stopCamera()
      // The PC hears this with its next pings, five a second, and can then say what happened.
      tell("", STOPPED)
      if (!job.stop) Thread.sleep(600)
    } finally {
      stopCamera()
      Core.close()
    }
  }

  /** The scanner or another app may need a moment to let go of the camera. */
  private fun <T> retry(action: () -> T): T {
    repeat(4) { runCatching(action).onSuccess { return it }.onFailure { Thread.sleep(300) } }
    return action()
  }

  private fun measure() = begin { job ->
    val stop = listOf(Choice("Stop", PLAIN, run = ::listen))
    val best =
      LatencyTuner(applicationContext, { job.stop }) { test, of, mode ->
          val text = "Test $test of $of: ${name(mode)}. Leave the phone alone for a moment."
          show(job, Page(Skin.WORK, Art.STEP, "Measuring", text, stop, (test - 1f) / of))
        }
        .run()
    if (best == null) {
      val text = "The camera didn't answer. Restart the phone, then measure again."
      val choices = listOf(Choice("Measure again", MAIN, run = ::measure), Choice("Not now", BARE, run = ::listen))
      return@begin show(job, Page(Skin.STOP, Art.ERROR, "No answer", text, choices))
    }
    FastestMode(this).save(best.mode)
    val title = "${best.encoded.p95.roundToInt()} ms at ${name(best.mode)}"
    val text = "That is the fastest this camera can do. PhoneCam uses it from now on."
    show(job, Page(Skin.DONE, Art.OK, title, text, listOf(Choice("Done", MAIN, run = ::listen))))
  }

  private companion object {
    const val PREFIX = "PHONECAM1:"
    /** The PC looks for these words; see desktop/src/engine.rs. */
    const val STOPPED = "The camera stopped"
    const val PRIVACY = "https://github.com/ekhassan/PhoneCam/blob/main/docs/PRIVACY.md"
  }
}
