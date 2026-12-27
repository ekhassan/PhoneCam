package app.phonecam.phonecam

import java.nio.ByteBuffer

/** The shared Rust core (core/src/jni.rs): the encrypted link to the PC. One per process. */
object Core {
  init {
    System.loadLibrary("phonecam_core")
  }

  const val CONNECTED = 1
  const val DISCONNECTED = 2
  const val KEYFRAME = 3
  const val CONTROLS = 4

  @JvmStatic external fun open(key: ByteArray): Boolean

  @JvmStatic external fun close()

  /** Waits up to half a second for one of the values above; 0 means nothing happened. */
  @JvmStatic external fun event(): Int

  /** The camera settings behind the last [CONTROLS]. */
  @JvmStatic external fun controls(): ByteArray

  /** Tells the PC about this phone's cameras, in at most 1300 bytes. */
  @JvmStatic external fun info(text: ByteArray)

  /** Sends one frame from a direct buffer. [ageUs] counts from the start of its exposure. */
  @JvmStatic
  external fun send(buffer: ByteBuffer, offset: Int, size: Int, ageUs: Long, key: Boolean, hevc: Boolean)
}
