package app.phonecam.phonecam

import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.text.format.DateFormat
import android.text.format.DateUtils
import java.net.Inet4Address
import java.net.NetworkInterface
import java.security.SecureRandom
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale

/** A paired PC. [name] and [id] are empty until it connects, or if its app is older than 0.6. */
data class Pc(val key: String, val last: Long = 0, val cable: Boolean = false, val id: String = "", val name: String = "") {
  /** "Today at 14:10, Wi-Fi" */
  fun used(context: Context): String {
    if (last == 0L) return "Not used yet"
    val time = DateFormat.getTimeFormat(context).format(Date(last))
    val day =
      when {
        DateUtils.isToday(last) -> "Today at $time"
        DateUtils.isToday(last + DateUtils.DAY_IN_MILLIS) -> "Yesterday at $time"
        else -> SimpleDateFormat("d MMMM yyyy", Locale.ENGLISH).format(Date(last))
      }
    return "$day, ${if (cable) "cable" else "Wi-Fi"}"
  }

  val label
    get() = name.ifEmpty { "Paired PC" }
}

/** The paired PCs, the last used one first. Kept on this phone only. */
class PairedPcs(context: Context) {
  private val prefs = context.getSharedPreferences("pairing", Context.MODE_PRIVATE)

  /** Tells a PC that this is the same phone when it is paired again. */
  val me: String =
    prefs.getString("id", null) ?: ByteArray(4).also(SecureRandom()::nextBytes).hex().also { prefs.edit().putString("id", it).apply() }

  @Volatile
  var list: List<Pc> = load()
    private set(value) {
      field = value.sortedByDescending { it.last }
      // Before 0.6 there was only one PC, under "key".
      prefs.edit().putString("pcs", write(field)).remove("key").apply()
    }

  /** All keys, in the order of [list]. */
  val keys
    get() = list.fold(ByteArray(0)) { all, pc -> all + parseKey(pc.key)!! }

  private fun load(): List<Pc> {
    val text = prefs.getString("pcs", null)
    if (text != null) return read(text)
    return listOfNotNull(prefs.getString("key", null)?.takeIf { parseKey(it) != null }?.let(::Pc))
  }

  @Synchronized
  fun add(key: String) {
    if (list.none { it.key == key }) list = list + Pc(key)
  }

  @Synchronized
  fun remove(pc: Pc) {
    list = list.filter { it.key != pc.key }
  }

  /** The PC with this key is in use. If it was paired before with another key, that one is over. */
  @Synchronized
  fun used(key: String, cable: Boolean, id: String, name: String) {
    if (list.none { it.key == key }) return // removed meanwhile
    val clean = name.replace(Regex("[\\r\\n]"), " ")
    val pc = Pc(key, System.currentTimeMillis(), cable, id.filter(Char::isLetterOrDigit), clean)
    list = list.filter { it.key != key && (pc.id.isEmpty() || it.id != pc.id) } + pc
  }

  companion object {
    // The name is last, because it may contain anything.
    fun write(list: List<Pc>) = list.joinToString("\n") { "${it.key};${it.last};${if (it.cable) 1 else 0};${it.id};${it.name}" }

    fun read(text: String) =
      text.lines().mapNotNull { line ->
        val f = line.split(";", limit = 5)
        if (f.size < 5 || parseKey(f[0]) == null) null else Pc(f[0], f[1].toLongOrNull() ?: 0, f[2] == "1", f[3], f[4])
      }
  }
}

fun ByteArray.hex() = joinToString("") { "%02X".format(it) }

fun parseKey(hex: String): ByteArray? {
  if (hex.length != 64) return null
  return ByteArray(32) { i -> (hex.substring(2 * i, 2 * i + 2).toIntOrNull(16) ?: return null).toByte() }
}

/** This phone's address on the cable to a PC, and the bits of that network. Null without USB tethering. */
fun tethered(): Pair<ByteArray, Int>? =
  runCatching {
      NetworkInterface.getNetworkInterfaces()
        .asSequence()
        .filter { it.name.matches(Regex("(rndis|usb|ncm)\\d+")) && it.isUp }
        .flatMap { it.interfaceAddresses }
        .firstOrNull { it.address is Inet4Address }
        ?.let { it.address.address to it.networkPrefixLength.toInt() }
    }
    .getOrNull()

/** Android sends this, and keeps the last one, whenever a USB cable comes or goes. */
const val USB_STATE = "android.hardware.usb.action.USB_STATE"

/** Whether a computer is at the other end of the cable. A charger or a charge-only cable doesn't count. */
fun plugged(state: Intent?) = state?.getBooleanExtra("connected", false) == true

fun plugged(context: Context) = plugged(context.registerReceiver(null, IntentFilter(USB_STATE)))
