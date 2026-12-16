// The app: a `NativeActivity` with no Java in it. The library comes from `cargo ndk` (`../crates/rbr-android`),
// which CI runs before Gradle; Gradle only packages it with the manifest.
plugins {
    id("com.android.application")
}

android {
    namespace = "dev.rerbr.android"
    compileSdk = 35

    defaultConfig {
        applicationId = "dev.rerbr.android"
        // The S22 ships Android 12 (API 31); 26 is what winit and wgpu ask for.
        minSdk = 26
        targetSdk = 35
        versionCode = 1
        versionName = "0.1.0-alpha.10"
        // One ABI: the S22 is arm64-v8a.
        ndk {
            abiFilters += "arm64-v8a"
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
