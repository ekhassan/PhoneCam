package app.phonecam.phonecam

import android.app.UiModeManager
import android.content.Context
import android.content.res.ColorStateList
import android.content.res.Configuration
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.Path
import android.graphics.RectF
import android.graphics.drawable.GradientDrawable
import android.graphics.drawable.RippleDrawable
import android.graphics.text.LineBreaker
import android.os.Build
import android.text.SpannableString
import android.text.style.ImageSpan
import android.util.TypedValue
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.view.ViewGroup.LayoutParams.MATCH_PARENT
import android.view.ViewGroup.LayoutParams.WRAP_CONTENT
import android.view.Window
import android.widget.Button
import android.widget.FrameLayout
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import kotlin.math.cos
import kotlin.math.min
import kotlin.math.roundToInt
import kotlin.math.sin

/** Background, the lens's quiet lines, text, second text, and the sign in the lens. */
class Shades(back: Long, line: Long, text: Long, second: Long, sign: Long = text) {
  val back = back.toInt()
  val line = line.toInt()
  val text = text.toInt()
  val second = second.toInt()
  val sign = sign.toInt()
}

/** The colours of each state, for the phone's dark and light theme. From design/design-system.html. */
enum class Skin(private val dark: Shades, private val light: Shades = dark) {
  PAIR(
    Shades(0xFF3F5D94, 0xFF5779B9, 0xFFF8FAFE, 0xFFDFE8F9),
    Shades(0xFFF8FAFE, 0xFFA3BBE7, 0xFF080F1C, 0xFF3A4559),
  ),
  READY(
    Shades(0xFF2F446D, 0xFF3F5D94, 0xFFF8FAFE, 0xFFC5D5F2),
    Shades(0xFFDFE8F9, 0xFFA3BBE7, 0xFF080F1C, 0xFF3A4559),
  ),
  WORK(
    Shades(0xFF202E46, 0xFF3F5D94, 0xFFEFF4FC, 0xFFA3BBE7),
    Shades(0xFFC5D5F2, 0xFF7D9CD4, 0xFF080F1C, 0xFF3A4559),
  ),
  /** Dark in both themes: a bright screen would cost power, warm the phone and shine at you. */
  SEND(Shades(0xFF080F1C, 0xFF2F446D, 0xFFC5D5F2, 0xFFA3BBE7)),
  /** Over the camera's picture. */
  SCAN(Shades(0xFF000000, 0xFFFFFFFF, 0xFFFFFFFF, 0xFFFFFFFF)),
  ASK(
    Shades(0xFF342306, 0xFF74500F, 0xFFF9E9D2, 0xFFD2C1A9, 0xFFFBBA52),
    Shades(0xFFF7E0BA, 0xFFD9B982, 0xFF221602, 0xFF503C17, 0xFFA7610C),
  ),
  STOP(
    Shades(0xFF3B1C1A, 0xFF83423E, 0xFFFFE3DF, 0xFFD8BBB8, 0xFFF97770),
    Shades(0xFFFFD6D1, 0xFFEDAAA4, 0xFF28100F, 0xFF5C332F, 0xFFC51E21),
  ),
  DONE(
    Shades(0xFF112D1A, 0xFF2B663E, 0xFFDBF2E0, 0xFFB3CBB8, 0xFF69D98D),
    Shades(0xFFC9EED1, 0xFF97CDA5, 0xFF081D0F, 0xFF254930, 0xFF146C39),
  );

  fun shades(night: Boolean) = if (night) dark else light
}

/** The user's choice between the phone's own theme and a fixed one. */
class Theme(private val context: Context) {
  private val prefs = context.getSharedPreferences("look", Context.MODE_PRIVATE)

  /** An index into [NAMES]. */
  var choice: Int
    get() = prefs.getInt("theme", 0).coerceIn(NAMES.indices)
    set(value) {
      prefs.edit().putInt("theme", value).apply()
      // So Android draws the moment before the app in the same theme.
      if (Build.VERSION.SDK_INT >= 31) context.getSystemService(UiModeManager::class.java).setApplicationNightMode(value)
    }

  val night
    get() =
      when (choice) {
        1 -> false
        2 -> true
        else -> context.resources.configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK == Configuration.UI_MODE_NIGHT_YES
      }

  companion object {
    /** In the order of UiModeManager.MODE_NIGHT_AUTO, _NO and _YES. */
    val NAMES = listOf("System", "Light", "Dark")
  }
}

enum class Art { OFF, READY, ON, STEP, AIM, CAUTION, ERROR, OK }

class Choice(val label: String, val kind: Kind, val icon: Int = 0, val run: () -> Unit) {
  enum class Kind { MAIN, PLAIN, BARE }
}

class Page(
  val skin: Skin,
  val art: Art,
  val title: String,
  val text: String = "",
  val choices: List<Choice> = emptyList(),
  /** For [Art.STEP]: how much of the scale is filled, 0 to 1. */
  val done: Float = 0f,
  /** A round button for the settings. */
  val menu: (() -> Unit)? = null,
  /** Where the phone's back button leads; null leaves the app. */
  val back: (() -> Unit)? = null,
  /** Makes it a page with a list instead of the lens. */
  val rows: List<Row>? = null,
  /** Shows the app's icon and name over the text. */
  val brand: Boolean = false,
)

/** One entry of a list: it opens something, can be removed, or offers a choice. */
class Row(
  val icon: Int,
  val title: String,
  val text: String = "",
  val run: (() -> Unit)? = null,
  val remove: (() -> Unit)? = null,
  val options: Options? = null,
) {
  class Options(val names: List<String>, val current: Int, val pick: (Int) -> Unit)
}

/** Everything the app shows. It draws only when the page changes, because drawing delays the video. */
class Screen(context: Context, private val window: Window, private val theme: Theme) : FrameLayout(context) {
  private val lens = Lens(context)
  private val title = words(R.font.wide, 34f, 36f).apply {
    letterSpacing = -0.02f
    breakStrategy = LineBreaker.BREAK_STRATEGY_BALANCED
    isAccessibilityHeading = true
  }
  private val text = words(R.font.regular, 17f, 25f)
  private val buttons = LinearLayout(context).apply { orientation = LinearLayout.VERTICAL }
  private val column =
    LinearLayout(context).apply {
      orientation = LinearLayout.VERTICAL
      gravity = Gravity.BOTTOM
      setPadding(dp(20), dp(24), dp(20), dp(28))
      addView(title, LinearLayout.LayoutParams(MATCH_PARENT, WRAP_CONTENT).apply { setMargins(dp(8), 0, dp(8), dp(10)) })
      addView(text, LinearLayout.LayoutParams(MATCH_PARENT, WRAP_CONTENT).apply { setMargins(dp(8), 0, dp(8), 0) })
      addView(buttons, LinearLayout.LayoutParams(MATCH_PARENT, WRAP_CONTENT).apply { topMargin = dp(18) })
    }
  private val halves = LinearLayout(context)
  private val listing = LinearLayout(context).apply {
    orientation = LinearLayout.VERTICAL
    setPadding(dp(20), dp(12), dp(20), dp(28))
  }
  private val scroll = ScrollView(context).apply { isFillViewport = true }
  private var menu: View? = null
  private val warning =
    TextView(context).apply {
      typeface = resources.getFont(R.font.semi)
      setTextSize(TypedValue.COMPLEX_UNIT_SP, 16f)
      setTextColor(0xFFF9E9D2.toInt())
      background =
        GradientDrawable().apply {
          setColor(0xFF342306.toInt())
          setStroke(dp(1), 0xFF74500F.toInt())
          cornerRadius = dp(26).toFloat()
        }
      setPadding(dp(16), dp(15), dp(16), dp(15))
      setCompoundDrawablesRelativeWithIntrinsicBounds(R.drawable.caution, 0, 0, 0)
      compoundDrawablePadding = dp(12)
      accessibilityLiveRegion = View.ACCESSIBILITY_LIVE_REGION_POLITE
      visibility = View.GONE
    }
  private val calm = Runnable { warning.visibility = View.GONE }
  private var scanner: View? = null
  var page: Page? = null
    private set

  init {
    fitsSystemWindows = true
    addView(scroll, LayoutParams(MATCH_PARENT, MATCH_PARENT))
    addView(warning, LayoutParams(MATCH_PARENT, WRAP_CONTENT).apply { setMargins(dp(16), dp(8), dp(16), 0) })
    arrange()
  }

  private fun dp(value: Int) = (value * resources.displayMetrics.density).roundToInt()

  private fun words(font: Int, size: Float, line: Float) =
    TextView(context).apply {
      typeface = resources.getFont(font)
      setTextSize(TypedValue.COMPLEX_UNIT_SP, size)
      lineHeight = TypedValue.applyDimension(TypedValue.COMPLEX_UNIT_SP, line, resources.displayMetrics).roundToInt()
      accessibilityLiveRegion = View.ACCESSIBILITY_LIVE_REGION_POLITE
    }

  /** The lens above the words, or beside them on a phone that lies on its side. */
  private fun arrange() {
    val wide = resources.configuration.orientation == Configuration.ORIENTATION_LANDSCAPE
    halves.removeAllViews()
    halves.orientation = if (wide) LinearLayout.HORIZONTAL else LinearLayout.VERTICAL
    if (wide) {
      halves.addView(column, LinearLayout.LayoutParams(0, MATCH_PARENT, 1f))
      halves.addView(lens, LinearLayout.LayoutParams(0, MATCH_PARENT, 1f))
    } else {
      halves.addView(lens, LinearLayout.LayoutParams(MATCH_PARENT, 0, 1f))
      halves.addView(column, LinearLayout.LayoutParams(MATCH_PARENT, WRAP_CONTENT))
    }
  }

  override fun onConfigurationChanged(config: Configuration) {
    super.onConfigurationChanged(config)
    arrange()
    page?.let(::show) // the theme may have changed
  }

  fun show(page: Page) {
    val same = this.page?.title == page.title
    this.page = page
    val skin = page.skin.shades(theme.night)
    setBackgroundColor(skin.back)
    bars(skin)
    val body = if (page.rows == null) halves else listing
    if (scroll.getChildAt(0) !== body) {
      scroll.removeAllViews()
      scroll.addView(body, LayoutParams(MATCH_PARENT, WRAP_CONTENT))
    }
    menu?.let(::removeView)
    menu = page.menu?.let { round(R.drawable.setup, "Settings", skin, true, it) }
    menu?.let { addView(it, LayoutParams(dp(48), dp(48)).apply { setMargins(dp(20), dp(12), 0, 0) }) }
    if (page.rows != null) {
      if (!same) scroll.scrollTo(0, 0)
      return list(page, page.rows, skin)
    }
    lens.show(page, skin)
    title.setTextColor(skin.text)
    text.setTextColor(skin.second)
    // Setting the same words again would make a screen reader repeat them.
    if (title.text.toString() != page.title) title.text = page.title
    if (text.text.toString() != page.text) text.text = page.text
    text.visibility = if (page.text.isEmpty()) View.GONE else View.VISIBLE
    val live = if (page.art == Art.ON) dot() else null
    title.setCompoundDrawablesRelativeWithIntrinsicBounds(live, null, null, null)
    title.compoundDrawablePadding = dp(12)
    column.background =
      if (page.art != Art.AIM) null
      else GradientDrawable(GradientDrawable.Orientation.TOP_BOTTOM, intArrayOf(0, 0xCC000000.toInt()))
    buttons.removeAllViews()
    page.choices.forEach { buttons.addView(button(it, skin)) }
    buttons.visibility = if (page.choices.isEmpty()) View.GONE else View.VISIBLE
  }

  private fun list(page: Page, rows: List<Row>, skin: Shades) {
    listing.removeAllViews()
    val full = { LinearLayout.LayoutParams(MATCH_PARENT, WRAP_CONTENT) }
    val head = LinearLayout(context).apply { gravity = Gravity.CENTER_VERTICAL }
    page.back?.let { head.addView(round(R.drawable.back, "Back", skin, false, it), LinearLayout.LayoutParams(dp(48), dp(48))) }
    val name = words(R.font.wide, 26f, 30f).apply {
      text = page.title
      setTextColor(skin.text)
      isAccessibilityHeading = true
    }
    head.addView(name, LinearLayout.LayoutParams(0, WRAP_CONTENT, 1f).apply { marginStart = dp(8) })
    listing.addView(head, full().apply { setMargins(-dp(8), 0, 0, dp(10)) })
    if (page.brand) {
      val icon = ImageView(context).apply { setImageDrawable(context.packageManager.getApplicationIcon(context.packageName)) }
      listing.addView(icon, LinearLayout.LayoutParams(dp(88), dp(88)).apply { gravity = Gravity.CENTER_HORIZONTAL })
      val name = words(R.font.wide, 26f, 30f).apply {
        text = "PhoneCam"
        gravity = Gravity.CENTER
        setTextColor(skin.text)
      }
      listing.addView(name, full().apply { setMargins(0, dp(12), 0, dp(4)) })
    }
    if (page.text.isNotEmpty()) {
      val text = words(R.font.regular, 16f, 23f).apply {
        text = page.text
        if (page.brand) gravity = Gravity.CENTER
        setTextColor(skin.second)
      }
      listing.addView(text, full().apply { setMargins(dp(8), 0, dp(8), dp(12)) })
    }
    rows.forEach { listing.addView(row(it, skin), full().apply { topMargin = dp(8) }) }
    listing.addView(View(context), LinearLayout.LayoutParams(MATCH_PARENT, 0, 1f))
    page.choices.forEach { listing.addView(button(it, skin)) }
  }

  private fun faint(skin: Shades, alpha: Int) = skin.text and 0xFFFFFF or (alpha shl 24)

  private fun box(colour: Int, corner: Int) =
    GradientDrawable().apply {
      setColor(colour)
      cornerRadius = dp(corner).toFloat()
    }

  private fun touch(skin: Shades, back: GradientDrawable, corner: Int) =
    RippleDrawable(ColorStateList.valueOf(faint(skin, 0x33)), back, box(-1, corner))

  private fun picture(id: Int, colour: Int) =
    ImageView(context).apply {
      setImageResource(id)
      setColorFilter(colour)
      scaleType = ImageView.ScaleType.FIT_CENTER
    }

  private fun round(icon: Int, name: String, skin: Shades, filled: Boolean, run: () -> Unit) =
    picture(icon, skin.text).apply {
      setPadding(dp(13), dp(13), dp(13), dp(13))
      background = touch(skin, box(if (filled) faint(skin, 0x24) else 0, 24), 24)
      contentDescription = name
      setOnClickListener { run() }
    }

  private fun row(row: Row, skin: Shades): View {
    val back = box(faint(skin, 0x17), 32)
    val title = words(R.font.semi, 17f, 23f).apply {
      text = row.title
      setTextColor(skin.text)
    }
    val both = LinearLayout(context).apply {
      orientation = LinearLayout.VERTICAL
      addView(title)
    }
    if (row.text.isNotEmpty()) {
      both.addView(words(R.font.regular, 14.5f, 20f).apply {
        text = row.text
        setTextColor(skin.second)
      })
    }
    row.options?.let { options ->
      both.setPadding(dp(18), dp(16), dp(18), dp(18))
      both.background = back
      both.addView(choice(options, skin), LinearLayout.LayoutParams(MATCH_PARENT, dp(48)).apply { topMargin = dp(12) })
      return both
    }
    return LinearLayout(context).apply {
      gravity = Gravity.CENTER_VERTICAL
      minimumHeight = dp(68)
      setPadding(dp(18), dp(10), dp(10), dp(10))
      background = if (row.run == null) back else touch(skin, back, 32)
      addView(picture(row.icon, skin.text), LinearLayout.LayoutParams(dp(24), dp(24)))
      addView(both, LinearLayout.LayoutParams(0, WRAP_CONTENT, 1f).apply { setMargins(dp(14), 0, dp(8), 0) })
      row.remove?.let {
        addView(round(R.drawable.close, "Remove ${row.title}", skin, false, it), LinearLayout.LayoutParams(dp(48), dp(48)))
      }
      row.run?.let { run ->
        val go = picture(R.drawable.back, skin.second).apply { rotation = 180f }
        addView(go, LinearLayout.LayoutParams(dp(18), dp(18)).apply { marginEnd = dp(8) })
        isFocusable = true
        setOnClickListener { run() }
      }
    }
  }

  private fun choice(options: Row.Options, skin: Shades) =
    LinearLayout(context).apply {
      background = box(faint(skin, 0x17), 16)
      setPadding(dp(3), dp(3), dp(3), dp(3))
      options.names.forEachIndexed { i, name ->
        val on = i == options.current
        val part = TextView(context).apply {
          text = name
          gravity = Gravity.CENTER
          typeface = resources.getFont(if (on) R.font.semi else R.font.regular)
          setTextSize(TypedValue.COMPLEX_UNIT_SP, 16f)
          setTextColor(if (on) skin.back else skin.text)
          background = touch(skin, box(if (on) skin.text else 0, 13), 13)
          isSelected = on
          setOnClickListener { options.pick(i) }
        }
        addView(part, LinearLayout.LayoutParams(0, MATCH_PARENT, 1f))
      }
    }

  /** Puts the camera's picture behind everything, or takes it away. */
  fun film(view: View?) {
    scanner?.let(::removeView)
    scanner = view
    view?.let { addView(it, 0, LayoutParams(MATCH_PARENT, MATCH_PARENT, Gravity.CENTER)) }
    removeCallbacks(calm)
    calm.run()
  }

  /** Shows a message at the top for three seconds after the last call. */
  fun warn(message: String) {
    if (warning.visibility != View.VISIBLE) {
      warning.text = message
      warning.visibility = View.VISIBLE
    }
    removeCallbacks(calm)
    postDelayed(calm, 3000)
  }

  @Suppress("DEPRECATION") // the replacement needs Android 11; newer versions ignore the colours
  private fun bars(skin: Shades) {
    window.statusBarColor = skin.back
    window.navigationBarColor = skin.back
    val light = View.SYSTEM_UI_FLAG_LIGHT_STATUS_BAR or View.SYSTEM_UI_FLAG_LIGHT_NAVIGATION_BAR
    // On the outermost view, because Android puts the flags from themes.xml there and adds them up.
    window.decorView.systemUiVisibility = if (Color.luminance(skin.back) > 0.5f) light else 0
  }

  private fun dot() =
    GradientDrawable().apply {
      shape = GradientDrawable.OVAL
      setColor(0xFF7EE59D.toInt())
      setSize(dp(16), dp(16))
    }

  private fun button(choice: Choice, skin: Shades): Button {
    val back =
      when (choice.kind) {
        Choice.Kind.MAIN -> skin.text
        Choice.Kind.PLAIN -> faint(skin, 0x24)
        Choice.Kind.BARE -> Color.TRANSPARENT
      }
    val front = if (choice.kind == Choice.Kind.MAIN) skin.back else skin.text
    return Button(context).apply {
      text = choice.label
      typeface = resources.getFont(R.font.semi)
      setTextSize(TypedValue.COMPLEX_UNIT_SP, 17f)
      setTextColor(front)
      isAllCaps = false
      letterSpacing = 0f
      stateListAnimator = null
      minHeight = dp(58)
      background = RippleDrawable(ColorStateList.valueOf(front and 0xFFFFFF or (0x33 shl 24)), box(back, 32), box(-1, 32))
      if (choice.icon != 0) {
        // Next to the words, not at the button's edge.
        val icon = context.getDrawable(choice.icon)!!.mutate().apply {
          setTint(front)
          setBounds(0, 0, dp(22), dp(22))
        }
        val label = SpannableString("   ${choice.label}")
        label.setSpan(ImageSpan(icon, ImageSpan.ALIGN_CENTER), 0, 1, 0)
        text = label
        contentDescription = choice.label
      }
      setOnClickListener { choice.run() }
      layoutParams = LinearLayout.LayoutParams(MATCH_PARENT, WRAP_CONTENT).apply { topMargin = dp(8) }
    }
  }
}

/** The big lens, on a grid of 200. */
private class Lens(context: Context) : View(context) {
  private val paint = Paint(Paint.ANTI_ALIAS_FLAG)
  private val density = resources.displayMetrics.density
  private var page: Page? = null
  private var skin: Shades? = null

  fun show(page: Page, skin: Shades) {
    val same = this.skin === skin && this.page?.let { it.art == page.art && it.done == page.done } == true
    this.page = page
    this.skin = skin
    if (!same) invalidate()
  }

  init {
    importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_NO // the words say the same
  }

  private fun Canvas.ring(radius: Float, width: Float, colour: Int) {
    stroke(width, colour)
    drawCircle(100f, 100f, radius, paint)
  }

  private fun Canvas.disc(radius: Float, colour: Int) {
    fill(colour)
    drawCircle(100f, 100f, radius, paint)
  }

  private fun stroke(width: Float, colour: Int) {
    paint.style = Paint.Style.STROKE
    paint.strokeWidth = width
    paint.strokeCap = Paint.Cap.ROUND
    paint.strokeJoin = Paint.Join.ROUND
    paint.color = colour
  }

  private fun fill(colour: Int) {
    paint.style = Paint.Style.FILL
    paint.color = colour
  }

  override fun onDraw(canvas: Canvas) {
    val page = page ?: return
    val skin = skin ?: return
    if (page.art == Art.AIM) return aim(canvas)
    val top = 20 * density
    val size = min(470 * density, height - top)
    if (size < 120 * density) return // no room next to very large text
    canvas.translate(width - 0.655f * size, top)
    canvas.scale(size / 200, size / 200)
    val art = page.art
    val lit = if (art == Art.ON || art == Art.OK) 60 else if (art == Art.STEP) (page.done * 60).roundToInt() else 0
    for (i in 0 until 60) {
      val way = Math.toRadians(i * 6.0 - 90)
      val (x, y) = cos(way).toFloat() to sin(way).toFloat()
      val end = if (i % 5 == 0) 98 else 95
      stroke(2.2f, if ((i + 30) % 60 < lit) skin.sign else skin.line)
      canvas.drawLine(100 + 87 * x, 100 + 87 * y, 100 + end * x, 100 + end * y, paint)
    }
    val bright = art == Art.READY || art == Art.ON || art == Art.OK
    canvas.ring(76f, if (bright) 3f else 1.6f, if (bright) skin.sign else skin.line)
    when (art) {
      Art.OFF -> canvas.ring(48f, 5f, skin.sign)
      Art.STEP, Art.READY -> {
        canvas.ring(48f, 5f, skin.sign)
        canvas.disc(if (art == Art.READY) 22f else 16f, skin.sign)
      }
      Art.ON -> {
        canvas.disc(58f, skin.sign)
        stroke(6f, skin.back and 0xFFFFFF or (0xBF shl 24))
        canvas.drawArc(RectF(64f, 64f, 136f, 136f), 180f, 90f, false, paint)
      }
      else -> sign(canvas, art, skin)
    }
  }

  /** The status marks, on their own grid of 16. */
  private fun sign(canvas: Canvas, art: Art, skin: Shades) {
    canvas.translate(100f, 100f)
    canvas.scale(7.6f, 7.6f)
    canvas.translate(-8f, -8f)
    fun line(vararg at: Float) {
      stroke(1.8f, skin.back)
      canvas.drawPath(path(at, false), paint)
    }
    fill(skin.sign)
    when (art) {
      Art.OK -> {
        canvas.drawCircle(8f, 8f, 7f, paint)
        line(4.9f, 8.3f, 7.1f, 10.5f, 11.1f, 5.9f)
      }
      Art.CAUTION -> {
        stroke(1.4f, skin.sign)
        paint.style = Paint.Style.FILL_AND_STROKE
        canvas.drawPath(path(floatArrayOf(8f, 1.8f, 15f, 14f, 1f, 14f), true), paint)
        line(8f, 6f, 8f, 9.8f)
        fill(skin.back)
        canvas.drawCircle(8f, 12f, 1.1f, paint)
      }
      else -> {
        val corners = floatArrayOf(5.1f, 1f, 10.9f, 1f, 15f, 5.1f, 15f, 10.9f, 10.9f, 15f, 5.1f, 15f, 1f, 10.9f, 1f, 5.1f)
        canvas.drawPath(path(corners, true), paint)
        line(5.4f, 5.4f, 10.6f, 10.6f)
        line(10.6f, 5.4f, 5.4f, 10.6f)
      }
    }
  }

  private fun path(at: FloatArray, closed: Boolean) =
    Path().apply {
      moveTo(at[0], at[1])
      for (i in 2 until at.size step 2) lineTo(at[i], at[i + 1])
      if (closed) close()
    }

  /** Four corners around the place for the code. */
  private fun aim(canvas: Canvas) {
    val size = min(236 * density, min(width, height) * 0.8f)
    canvas.translate((width - size) / 2, (height - size) / 2)
    canvas.scale(size / 24, size / 24)
    val corner =
      Path().apply {
        moveTo(1f, 6f)
        lineTo(1f, 3f)
        arcTo(RectF(1f, 1f, 5f, 5f), 180f, 90f)
        lineTo(6f, 1f)
      }
    // A dark edge keeps it visible on a white wall.
    for ((width, colour) in listOf(1.1f to 0x66000000, 0.7f to -1)) {
      stroke(width, colour)
      repeat(4) {
        canvas.drawPath(corner, paint)
        canvas.rotate(90f, 12f, 12f)
      }
    }
  }
}
