plugins { id("com.android.application") }

// Both apps have the version at the top of the changelog.
val (major, minor, patch) =
  Regex("""(?m)^## \[(\d+)\.(\d+)\.(\d+)]""")
    .find(rootDir.resolveSibling("CHANGELOG.md").readText())!!
    .groupValues.drop(1).map(String::toInt)

// Made by android/make-key.ps1. Without it, builds are signed with this computer's debug key.
val keystore: String? = System.getenv("ANDROID_KEYSTORE_FILE")

android {
  namespace = "app.phonecam.phonecam"
  compileSdk = 36
  ndkVersion = "28.2.13676358"

  defaultConfig {
    applicationId = "app.phonecam.phonecam" // permanent after the first Play upload; see docs/PLAN.md
    minSdk = 29
    targetSdk = 36
    versionCode = major * 1_000_000 + minor * 1_000 + patch
    versionName = "$major.$minor.$patch"
  }

  buildFeatures { buildConfig = true }

  signingConfigs {
    if (keystore != null) {
      create("release") {
        storeFile = file(keystore)
        storePassword = System.getenv("ANDROID_KEYSTORE_PASSWORD")
        keyAlias = "phonecam"
        keyPassword = storePassword
      }
    }
  }

  buildTypes {
    release {
      isMinifyEnabled = true
      isShrinkResources = true
      proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard.pro")
      signingConfig = signingConfigs.getByName(if (keystore != null) "release" else "debug")
    }
  }
}

dependencies { implementation("com.google.zxing:core:3.5.3") }

// The shared Rust core, always optimised. Needs cargo-ndk.
val rust =
  tasks.register<Exec>("rustCore") {
    workingDir = rootDir.parentFile
    environment("ANDROID_NDK_HOME", androidComponents.sdkComponents.ndkDirectory.get().asFile.path)
    commandLine(
      "cargo", "ndk", "-t", "arm64-v8a", "-t", "armeabi-v7a", "-P", "29",
      "-o", file("src/main/jniLibs").path, "build", "--release", "-p", "phonecam-core",
    )
  }

tasks.named("preBuild") { dependsOn(rust) }
