// The APK's build: one module, no Java, the native library that `crates/rbr-android` builds.
pluginManagement {
    repositories {
        google()
        mavenCentral()
        gradlePluginPortal()
    }
}

dependencyResolutionManagement {
    repositories {
        google()
        // Maven Central answers 429 to shared CI addresses; this is Google's mirror of the same artifacts, and
        // Gradle falls through to the next repository when an artifact is missing from one.
        maven("https://maven-central.storage-download.googleapis.com/maven2/")
        mavenCentral()
    }
}

rootProject.name = "rerbr"
include(":app")
