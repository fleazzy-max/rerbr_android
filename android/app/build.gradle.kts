// The app: a `NativeActivity` with no Java in it. The library comes from `cargo ndk` (`../crates/rbr-android`),
// which CI runs before Gradle; Gradle only packages it with the manifest.
plugins {
    id("com.android.application")
}

// The one debug key, kept in the repository: every build is signed with it, so an APK installs over the last one and
// the phone keeps its data. It is a debug key whose password is published here on purpose — a release key would never
// live in the tree.
val debugKeystore = rootProject.file("../keystore/debug.jks")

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

    // One APK, not one per ABI: the phone installs a single file and the CI's emulator installs the same one. Both
    // 64-bit ABIs are inside — arm64-v8a for the phones, x86_64 for the emulator — because the physics engine
    // reserves four gigabytes of address space, which no 32-bit ARM process can have.
    defaultConfig {
        ndk {
            abiFilters += listOf("arm64-v8a", "x86_64")
        }
    }

    signingConfigs {
        getByName("debug") {
            if (debugKeystore.exists()) {
                storeFile = debugKeystore
                storePassword = "android"
                keyAlias = "rbr"
                keyPassword = "android"
                storeType = "JKS"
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
