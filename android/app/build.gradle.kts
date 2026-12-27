plugins { id("com.android.application") }

android {
  namespace = "app.phonecam.phonecam"
  compileSdk = 36
  ndkVersion = "28.2.13676358"

  defaultConfig {
    applicationId = "app.phonecam.phonecam" // permanent after the first Play upload; see docs/PLAN.md
    minSdk = 29
    targetSdk = 36
    versionCode = 1
    versionName = "0.2"
  }

  buildFeatures { buildConfig = true }

  buildTypes {
    release {
      isMinifyEnabled = true
      isShrinkResources = true
      proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard.pro")
      signingConfig = signingConfigs.getByName("debug") // until there is a Play upload key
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
