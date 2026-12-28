package app.phonecam.phonecam

import android.Manifest
import android.app.Activity
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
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
 * The whole app: pair once, then stream whenever a paired PC asks, while this screen is open.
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

  private lateinit var pcs: PairedPcs
  private lateinit var theme: Theme

  /** What to go back to when the app is opened again. */
  private var here: () -> Unit = ::listen

  /** A computer is at the other end of the USB cable. */
  @Volatile private var plugged = false
  private val cableWatcher =
    object : BroadcastReceiver() {
      override fun onReceive(context: Context, intent: Intent) {
        plugged = plugged(intent)
      }
    }

  /** The last request from a PC to show the tethering settings. Each is followed once. */
  @Volatile private var followed = 0L

  override fun onCreate(state: Bundle?) {
    super.onCreate(state)
    window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
    pcs = PairedPcs(this)
    theme = Theme(this)
    screen = Screen(this, window, theme)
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
    plugged = plugged(this)
    registerReceiver(cableWatcher, IntentFilter(USB_STATE))
    if (scanner == null) here()
  }

  override fun onStop() {
    end()
    unregisterReceiver(cableWatcher)
    wifiLock?.release()
    super.onStop()
  }

  override fun onDestroy() {
    worker.shutdown()
    super.onDestroy()
  }

  @Deprecated("The new way needs Android 13") // the manifest keeps this one working on newer versions
  override fun onBackPressed() {
    screen.page?.back?.invoke() ?: @Suppress("DEPRECATION") super.onBackPressed()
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
    screen.show(Page(Skin.SCAN, Art.AIM, "Point at the code", choices = listOf(Choice("Cancel", PLAIN, run = ::stopScan)), back = ::stopScan))
  }

  private fun scanFailed(why: String) {
    Log.w(TAG, why)
    screen.film(null)
    scanner = null
    screen.show(stopped(::scan))
  }

  private fun read(code: String) {
    val hex = code.removePrefix(PREFIX)
    if (hex != code && parseKey(hex) != null) paired(hex)
    else screen.warn("That code isn't from PhoneCam. Scan the one in the PC app.")
  }

  private fun paired(hex: String) {
    if (parseKey(hex) == null) return
    pcs.add(hex.uppercase())
    stopScan()
  }

  private fun stopScan() {
    screen.film(null)
    scanner = null
    listen()
  }

  /** Pairs or goes on over a cable: waits for the plug, then for USB tethering, then for the PC. */
  private fun cable() {
    here = ::cable
    begin(::meet)
  }

  private fun meet(job: Job) {
    val scan = listOf(Choice("Scan the code instead", BARE, run = ::scan)).filter { pcs.list.isEmpty() }
    val leave = scan.ifEmpty { listOf(Choice("Cancel", BARE, run = ::listen)) }
    var step = -1
    var cable: Pair<ByteArray, Int>?
    while (true) {
      cable = tethered()
      val now = if (cable != null) 2 else if (plugged) 1 else 0
      if (now != step) {
        step = now
        val open = Choice("Open the setting", MAIN) { openTethering() }
        val back = ::listen
        when (step) {
          0 -> {
            val text = "Connect the phone to your PC with a USB cable. Some cables can only charge."
            show(job, Page(Skin.WORK, Art.OFF, "Plug in the cable", text, leave, back = back))
          }
          1 -> {
            val text = "Android lets only you turn it on. PhoneCam opens the screen. Come back here afterwards."
            show(job, Page(Skin.ASK, Art.CAUTION, "Turn on USB tethering", text, listOf(open) + leave, back = back))
          }
        }
      }
      if (cable != null || job.stop) break
      Thread.sleep(300)
    }
    if (job.stop) return
    val (address, bits) = cable!!
    if (!Core.open(pcs.keys, address, bits)) return show(job, taken(::cable))
    try {
      val cancel = listOf(Choice("Cancel", BARE, run = ::listen))
      val known = pcs.list.isNotEmpty()
      val title = if (known) "The cable works" else "Now press Pair on your PC"
      val text =
        if (known) "Start PhoneCam on your PC. It connects by itself. A new PC asks first if it may pair this phone."
        else "The cable works. Start PhoneCam on your PC: it asks if it may pair this phone."
      show(job, Page(Skin.WORK, Art.READY, title, text, cancel, back = ::listen))
      Core.info(aboutMe().toByteArray())
      var stranger = false
      while (!job.stop) {
        when (Core.event()) {
          Core.CONNECTED -> {
            stranger = Core.peer() < 0
            if (!stranger) break // a PC that is paired already: it finds the phone again at once
          }
          Core.CONTROLS -> {
            val wanted = lines(Core.controls())
            val key = wanted["key"].orEmpty()
            // Only this way: a paired PC has no reason to send a key.
            if (stranger && parseKey(key) != null) {
              pcs.add(key)
              pcs.used(key, true, wanted["pcid"].orEmpty(), wanted["pc"].orEmpty())
              break
            }
          }
          Core.DISCONNECTED -> stranger = false
        }
        if (tethered() == null) return next(job, ::cable) // unplugged, or switched off again
      }
    } finally {
      Core.close()
    }
    next(job, ::listen)
  }

  /** Goes on with something else, unless the user already did. */
  private fun next(job: Job, what: () -> Unit) = runOnUiThread { if (this.job === job) what() }

  /** Only the user may switch tethering on. Android has a screen for it, but not under one name. */
  private fun openTethering() {
    val ways =
      listOf(
        Intent("android.settings.TETHER_SETTINGS"),
        Intent().setClassName("com.android.settings", "com.android.settings.TetherSettings"),
        Intent(Settings.ACTION_WIRELESS_SETTINGS),
      )
    ways.any { way -> runCatching { startActivity(way) }.onFailure { Log.w(TAG, "no $way", it) }.isSuccess }
  }

  private fun lines(text: ByteArray) =
    text.decodeToString().lines().associate { it.substringBefore('=') to it.substringAfter('=', "") }

  /** What a PC may know before it is paired: this phone's name. */
  private fun aboutMe() = describeCameras(this).lines().first()

  // Settings. The link is closed meanwhile, so no video takes this screen away.

  private fun settings() {
    end()
    here = ::settings
    val count = pcs.list.size
    val rows =
      listOf(
        Row(R.drawable.pc, "Paired PCs", if (count == 0) "None yet" else if (count == 1) "1 PC" else "$count PCs", ::pairedPcs),
        Row(0, "Theme", options = Row.Options(Theme.NAMES, theme.choice) {
          theme.choice = it
          settings()
        }),
        Row(R.drawable.timer, "Measure the camera", "Finds the fastest mode again", { withCamera(::measure) }),
        Row(R.drawable.phone, "About PhoneCam", "Version, privacy and licences", ::about),
      )
    screen.show(Page(Skin.WORK, Art.OFF, "Settings", back = ::listen, rows = rows))
  }

  private fun pairedPcs() {
    end()
    here = ::pairedPcs
    val rows = pcs.list.map { pc -> Row(R.drawable.pc, pc.label, pc.used(this), remove = { ask(pc) }) }
    val text = if (rows.isEmpty()) "No PC is paired yet." else ""
    val pair = Choice(if (rows.isEmpty()) "Pair with a PC" else "Pair with another PC", MAIN, R.drawable.scan, ::scan)
    screen.show(Page(Skin.WORK, Art.OFF, "Paired PCs", text, listOf(pair), back = ::settings, rows = rows))
  }

  private fun ask(pc: Pc) {
    val text = "It can't use this phone's camera until you pair it again."
    val rest = if (pcs.list.size > 1) " Your other PCs stay." else ""
    val remove = Choice("Remove it", BARE) {
      pcs.remove(pc)
      pairedPcs()
    }
    val choices = listOf(Choice("Keep it", MAIN, run = ::pairedPcs), remove)
    screen.show(Page(Skin.ASK, Art.CAUTION, "Remove ${pc.label}?", text + rest, choices, back = ::pairedPcs))
  }

  private fun about() {
    end()
    here = ::about
    val rows =
      listOf(
        Row(R.drawable.lock, "Privacy", run = { browse("$SOURCE/blob/main/docs/PRIVACY.md") }),
        Row(R.drawable.code, "Source code", "On GitHub", { browse(SOURCE) }),
        Row(R.drawable.flag, "Report a problem", run = { browse("$SOURCE/issues") }),
        Row(R.drawable.copy, "Licences", "PhoneCam and its parts", ::licences),
      )
    val text = "Version ${BuildConfig.VERSION_NAME}\nYour phone as a webcam for your PC. The video goes straight to it, never over the internet."
    screen.show(Page(Skin.WORK, Art.OFF, "About", text, back = ::settings, rows = rows, brand = true))
  }

  private fun licences() {
    here = ::licences
    val own = "PhoneCam is free software under the Apache License 2.0.\n\n"
    val parts = listOf("LICENSE-third-party.txt", "LICENSE-font.txt").joinToString("\n\n") { name ->
      assets.open(name).use { it.readBytes().decodeToString() }
    }
    screen.show(Page(Skin.WORK, Art.OFF, "Licences", own + parts, back = ::about, rows = emptyList()))
  }

  private fun browse(address: String) {
    runCatching { startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(address))) }.onFailure { Log.w(TAG, "no browser", it) }
  }

  // Streaming

  private fun listen() {
    here = ::listen
    if (pcs.list.isEmpty()) {
      end()
      val choices = listOf(Choice("Scan the code", MAIN, R.drawable.scan, ::scan), Choice("Use a cable", PLAIN, R.drawable.cable, ::cable))
      val text = "Start PhoneCam on your PC. Then scan its code, or plug in a cable."
      screen.show(Page(Skin.PAIR, Art.OFF, "Connect to your PC", text, choices, menu = ::settings))
      return
    }
    screen.show(ready())
    withCamera { begin(::stream) }
  }

  private fun taken(again: () -> Unit) =
    Page(
      Skin.STOP,
      Art.ERROR,
      "Another app is in the way",
      "Close other phone camera apps, then try again.",
      listOf(Choice("Try again", MAIN, run = again)),
    )

  private fun ready() =
    Page(
      Skin.READY,
      Art.READY,
      "Ready",
      "Start PhoneCam on your PC. It connects by itself, over the cable or the same Wi-Fi.",
      listOf(
        Choice("Use a cable", PLAIN, R.drawable.cable, ::cable),
        Choice("Pair with another PC", PLAIN, R.drawable.scan, ::scan),
      ),
      menu = ::settings,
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

  private fun stream(job: Job) {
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
    val keys = pcs.list.map { it.key }
    if (!Core.open(pcs.keys, null, 0)) return show(job, taken(::listen))
    show(job, ready())
    val lost = AtomicReference<String>()
    var camera: Camera? = null
    var capture: Capture? = null
    var used = Controls()
    var cameras = describeCameras(this)
    var tried: Mode? = null
    /** The PC whose visit is already in the list. */
    var noted: String? = null
    var byCable = false
    var said = "" to ""
    var saidPlugged = plugged
    fun tell(now: String, error: String = "") {
      said = now to error
      saidPlugged = plugged
      val text = "$cameras\nid=${pcs.me}\nplugged=${if (saidPlugged) 1 else 0}\nnow=$now\nerror=$error"
      Core.info(text.toByteArray())
    }
    tell("")
    /** Drawn once per start and plug, because drawing delays the video. */
    fun showSending(mode: Mode) {
      val offer = saidPlugged && !byCable
      val way = if (byCable) "over the cable" else "over Wi-Fi"
      val text = "${name(mode)}, $way. " + if (offer) "A cable is plugged in." else "Keep this screen open."
      val move = Choice("Use the cable", PLAIN, R.drawable.cable) { openTethering() }
      show(job, Page(Skin.SEND, Art.ON, "Sending", text, listOf(move).filter { offer }))
    }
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
      val mode = fastest.pick(id, wanted)
      tried = mode
      capture = Capture(opened, mode, wanted) { buffer, offset, size, age, isKey ->
        Core.send(buffer, offset, size, age ?: 0, isKey, mode.hevc)
      }
      Log.i(TAG, "streaming $mode from camera $id")
      showSending(mode)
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
        if (lost.get() != null) return // see recover
        // Better a picture in the usual mode than none.
        Log.w(TAG, "refused $wanted", e)
        start(wanted.copy(size = "auto", hevc = false))
        tell(capture!!.mode.toString(), "The camera refused ${wanted.size}${if (wanted.hevc) " HEVC" else ""}.")
      }
    }
    /** Goes on without a mode that crashed the camera. */
    fun recover(why: String) {
      val mode = tried ?: error(why)
      if (!CrashedModes(this).blame(camera!!.id, mode, why, capture?.works == true)) error(why)
      Log.w(TAG, "$mode crashed the camera")
      stopCamera()
      Thread.sleep(CrashedModes.RESTART_MS)
      cameras = describeCameras(this)
      start(used)
      tell(capture!!.mode.toString(), "The camera refused ${mode.label}.")
    }
    try {
      while (!job.stop) {
        when (Core.event()) {
          Core.CONNECTED -> capture?.requestKeyframe() // otherwise the PC's settings start the camera
          Core.CONTROLS -> {
            val text = Core.controls()
            val wanted = lines(text)
            byCable = wanted["cable"] == "1"
            val pc = keys.getOrNull(Core.peer())
            val name = wanted["pc"].orEmpty()
            if (pc != null && pc != noted) {
              noted = pc
              pcs.used(pc, byCable, wanted["pcid"].orEmpty(), name)
            }
            val tether = wanted["tether"]?.toLongOrNull() ?: 0
            if (tether != 0L && tether != followed) {
              followed = tether
              next(job, ::openTethering)
            }
            change(Controls.parse(text.decodeToString()))
          }
          Core.DISCONNECTED -> {
            stopCamera()
            noted = null
            tell("")
            show(job, ready())
          }
          Core.KEYFRAME -> capture?.requestKeyframe()
        }
        if (plugged != saidPlugged) {
          tell(said.first, said.second)
          capture?.let { showSending(it.mode) }
        }
        lost.getAndSet(null)?.let(::recover)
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

  private fun measure() {
    here = ::listen
    begin(::measure)
  }

  private fun measure(job: Job) {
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
      return show(job, Page(Skin.STOP, Art.ERROR, "No answer", text, choices))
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
    const val SOURCE = "https://github.com/ekhassan/PhoneCam"
  }
}
