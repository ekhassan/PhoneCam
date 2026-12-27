package app.phonecam.phonecam

import android.Manifest
import android.app.Activity
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.wifi.WifiManager
import android.os.Bundle
import android.util.Log
import android.view.View
import android.view.WindowManager
import android.widget.Button
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicReference

/**
 * The whole app: pair once, then stream whenever the PC asks, while this screen is open.
 * Nothing on it moves during streaming, because on slow phones screen updates delay the video.
 */
class MainActivity : Activity() {
  private lateinit var status: TextView
  private lateinit var pair: Button
  private lateinit var test: Button
  private lateinit var column: LinearLayout
  private var scanner: QrScanner? = null
  private var afterPermission: (() -> Unit)? = null
  private var wifiLock: WifiManager.WifiLock? = null

  /** The camera and the link are used by one job at a time, always on this thread. */
  private val worker = Executors.newSingleThreadExecutor()
  private var job: Job? = null

  private class Job {
    @Volatile var stop = false
  }

  private val prefs
    get() = getSharedPreferences("pairing", MODE_PRIVATE)

  override fun onCreate(state: Bundle?) {
    super.onCreate(state)
    window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
    val pad = (24 * resources.displayMetrics.density).toInt()
    status = TextView(this).apply {
      textSize = 18f
      setPadding(0, 0, 0, pad)
      accessibilityLiveRegion = View.ACCESSIBILITY_LIVE_REGION_POLITE
    }
    pair = Button(this).apply { setOnClickListener { if (scanner == null) scan() else stopScan() } }
    test = Button(this).apply {
      text = "Measure camera delay (1 minute)"
      setOnClickListener { withCamera(::measure) }
    }
    column = LinearLayout(this).apply {
      orientation = LinearLayout.VERTICAL
      setPadding(pad, pad, pad, pad)
      addView(status)
      addView(pair)
      addView(test)
    }
    setContentView(
      ScrollView(this).apply {
        fitsSystemWindows = true
        addView(column)
      }
    )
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

  private fun say(text: String) = runOnUiThread { if (status.text != text) status.text = text }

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
    else say("PhoneCam needs the camera permission. You can allow it in the phone's settings.")
  }

  // Pairing

  private fun scan() = withCamera {
    end()
    say("Point the phone at the code in PhoneCam on your PC.")
    pair.text = "Cancel"
    test.visibility = View.GONE
    val view = QrScanner(this, ::say) { text ->
      if (text.startsWith(PREFIX)) runOnUiThread { if (scanner != null) paired(text.removePrefix(PREFIX)) }
    }
    scanner = view
    // The scanner frees the camera when its view goes away; `worker` retries if that takes a moment.
    column.addView(view)
  }

  private fun paired(hex: String) {
    if (parse(hex) == null) return say("That code isn't from PhoneCam.")
    prefs.edit().putString("key", hex).apply()
    stopScan()
  }

  private fun stopScan() {
    scanner?.let(column::removeView)
    scanner = null
    test.visibility = View.VISIBLE
    listen()
  }

  private fun parse(hex: String): ByteArray? {
    if (hex.length != 64) return null
    return ByteArray(32) { i -> (hex.substring(2 * i, 2 * i + 2).toIntOrNull(16) ?: return null).toByte() }
  }

  // Streaming

  private fun listen() {
    val key = prefs.getString("key", null)?.let(::parse)
    pair.text = if (key == null) "Pair with a PC" else "Pair with another PC"
    if (key == null) {
      end()
      say("Start PhoneCam on your PC. It shows a code; tap Pair and point this phone at it.")
      return
    }
    withCamera { begin { stream(it, key) } }
  }

  private fun stream(job: Job, key: ByteArray) {
    val fastest = FastestMode(this)
    if (!fastest.known) {
      say("Finding this phone's fastest camera mode. This takes up to a minute, only once.")
      runCatching { retry { LatencyTuner(applicationContext) {}.quick { job.stop } } }
        .onSuccess { if (it != null && !job.stop) fastest.save(it) }
        .onFailure { Log.w(TAG, "no fastest mode", it) } // streaming then uses a good guess
      if (job.stop) return
    }
    if (!Core.open(key)) return say("The network port is in use. Close other PhoneCam apps and try again.")
    say(WAITING)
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
      say("Sending video to your PC (${mode.size.height}p, ${mode.fps} fps). Keep this screen open.")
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
            say(WAITING)
          }
          Core.KEYFRAME -> capture?.requestKeyframe()
        }
        lost.get()?.let { error(it) }
      }
    } catch (e: Exception) {
      Log.w(TAG, "streaming stopped", e)
      say("The camera stopped: ${e.message}. Close other camera apps, then reopen PhoneCam.")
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

  private fun measure() = begin {
    runOnUiThread { listOf(pair, test).forEach { it.isEnabled = false } }
    val lines = StringBuilder()
    LatencyTuner(applicationContext) { line -> say(lines.appendLine(line).toString()) }.run()?.let(FastestMode(this)::save)
    runOnUiThread {
      listOf(pair, test).forEach { it.isEnabled = true }
    }
  }

  private companion object {
    const val PREFIX = "PHONECAM1:"
    const val WAITING = "Ready. Start PhoneCam on your PC. Use the same Wi-Fi, or a cable with USB tethering on."
  }
}
