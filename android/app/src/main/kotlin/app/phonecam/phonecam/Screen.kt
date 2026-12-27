package app.phonecam.phonecam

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
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import kotlin.math.cos
import kotlin.math.min
import kotlin.math.roundToInt
import kotlin.math.sin

/** Background, the lens's quiet lines, text, second text, and the sign in the lens. From design/design-system.html. */
enum class Skin(back: Long, line: Long, text: Long, second: Long, sign: Long = text) {
  PAIR(0xFF3F5D94, 0xFF5779B9, 0xFFF8FAFE, 0xFFDFE8F9),
  READY(0xFF2F446D, 0xFF3F5D94, 0xFFF8FAFE, 0xFFC5D5F2),
  WORK(0xFF202E46, 0xFF3F5D94, 0xFFEFF4FC, 0xFFA3BBE7),
  SEND(0xFF080F1C, 0xFF2F446D, 0xFFC5D5F2, 0xFFA3BBE7),
  SCAN(0xFF000000, 0xFFFFFFFF, 0xFFFFFFFF, 0xFFFFFFFF),
  ASK(0xFFF7E0BA, 0xFFD9B982, 0xFF221602, 0xFF503C17, 0xFFA7610C),
  STOP(0xFFFFD6D1, 0xFFEDAAA4, 0xFF28100F, 0xFF5C332F, 0xFFC51E21),
  DONE(0xFFC9EED1, 0xFF97CDA5, 0xFF081D0F, 0xFF254930, 0xFF146C39);

  val back = back.toInt()
  val line = line.toInt()
  val text = text.toInt()
  val second = second.toInt()
  val sign = sign.toInt()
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
)

/** Everything the app shows. It draws only when the page changes, because drawing delays the video. */
class Screen(context: Context, private val window: Window) : FrameLayout(context) {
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

  init {
    fitsSystemWindows = true
    val scroll = ScrollView(context).apply {
      isFillViewport = true
      addView(halves, LayoutParams(MATCH_PARENT, WRAP_CONTENT))
    }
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
  }

  fun show(page: Page) {
    setBackgroundColor(page.skin.back)
    lens.page = page
    title.setTextColor(page.skin.text)
    text.setTextColor(page.skin.second)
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
    page.choices.forEach { buttons.addView(button(it, page.skin)) }
    buttons.visibility = if (page.choices.isEmpty()) View.GONE else View.VISIBLE
    bars(page.skin)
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
  private fun bars(skin: Skin) {
    window.statusBarColor = skin.back
    window.navigationBarColor = skin.back
    val light = View.SYSTEM_UI_FLAG_LIGHT_STATUS_BAR or View.SYSTEM_UI_FLAG_LIGHT_NAVIGATION_BAR
    systemUiVisibility = if (Color.luminance(skin.back) > 0.5f) light else 0
  }

  private fun dot() =
    GradientDrawable().apply {
      shape = GradientDrawable.OVAL
      setColor(0xFF7EE59D.toInt())
      setSize(dp(16), dp(16))
    }

  private fun button(choice: Choice, skin: Skin): Button {
    val faint = skin.text and 0xFFFFFF or (0x24 shl 24)
    val back =
      when (choice.kind) {
        Choice.Kind.MAIN -> skin.text
        Choice.Kind.PLAIN -> faint
        Choice.Kind.BARE -> Color.TRANSPARENT
      }
    val front = if (choice.kind == Choice.Kind.MAIN) skin.back else skin.text
    fun shape(colour: Int) =
      GradientDrawable().apply {
        setColor(colour)
        cornerRadius = dp(32).toFloat()
      }
    return Button(context).apply {
      text = choice.label
      typeface = resources.getFont(R.font.semi)
      setTextSize(TypedValue.COMPLEX_UNIT_SP, 17f)
      setTextColor(front)
      isAllCaps = false
      letterSpacing = 0f
      stateListAnimator = null
      minHeight = dp(58)
      background = RippleDrawable(ColorStateList.valueOf(front and 0xFFFFFF or (0x33 shl 24)), shape(back), shape(-1))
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
  var page: Page? = null
    set(value) {
      val same = field?.let { it.skin == value?.skin && it.art == value.art && it.done == value.done }
      field = value
      if (same != true) invalidate()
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
    if (page.art == Art.AIM) return aim(canvas)
    val top = 20 * density
    val size = min(470 * density, height - top)
    if (size < 120 * density) return // no room next to very large text
    canvas.translate(width - 0.655f * size, top)
    canvas.scale(size / 200, size / 200)
    val (skin, art) = page.skin to page.art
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
  private fun sign(canvas: Canvas, art: Art, skin: Skin) {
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
