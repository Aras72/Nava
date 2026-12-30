// Nava Android — root build script.
// The Rust engine (nava-core) is built separately with cargo-ndk and dropped into
// app/src/main/jniLibs/arm64-v8a/libnava_core.so before Gradle packages the APK.
plugins {
    id("com.android.application") version "8.7.3" apply false
    id("org.jetbrains.kotlin.android") version "2.0.21" apply false
}
