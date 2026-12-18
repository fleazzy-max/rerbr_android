// The app: a `NativeActivity` with no Java in it. The library comes from `cargo ndk` (`../crates/rbr-android`),
// which CI runs before Gradle; Gradle only packages it with the manifest.
plugins {
    id("com.android.application")
}

// One debug key for every build, when CI provides it: an APK signed with a different key cannot be installed over the
// old one, and installing over is how the phone keeps its data. Without the variable the default debug key is used, so a
// local build still works.
val fixedKeystore: String? = System.getenv("DEBUG_KEYSTORE")

android {
    namespace = "dev.rerbr.android"
    compileSdk = 35

    defaultConfig {
        applicationId = "dev.rerbr.android"
        // 24 is Vulkan 1.0's own floor, which is the lowest the renderer is written against; the GLES fallback would
        // go lower but nothing here has been run on a phone that old.
        minSdk = 24
        targetSdk = 35
        versionCode = 1
        versionName = "0.1.0-alpha.10"
    }

    // One APK per ABI, so the phone downloads its own library and not two: the baseline (A04e, S22) is arm64-v8a,
    // and armeabi-v7a is for the phones that are not.
    splits {
        abi {
            isEnable = true
            reset()
            // arm64 for the phones, x86_64 for the emulator the CI runs: the physics engine needs a 64-bit address
            // space, so 32-bit ARM can never be built and an APK for it would only be a broken download.
            include("arm64-v8a", "x86_64")
            isUniversalApk = false
        }
    }

    signingConfigs {
        getByName("debug") {
            if (fixedKeystore != null) {
                storeFile = file(fixedKeystore)
                storePassword = System.getenv("DEBUG_KEYSTORE_PASSWORD")
                keyAlias = System.getenv("DEBUG_KEYSTORE_ALIAS")
                keyPassword = System.getenv("DEBUG_KEYSTORE_PASSWORD")
                storeType = "PKCS12"
            }
        }
    }

    buildTypes {
        debug {
            isMinifyEnabled = false
            isDebuggable = true
        }
        release {
            isMinifyEnabled = false
        }
    }

    sourceSets["main"].jniLibs.srcDirs("src/main/jniLibs")

    // The library keeps its debug symbols: a crash log's backtrace is the point of the debug APK.
    packaging {
        jniLibs {
            useLegacyPackaging = false
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
}
