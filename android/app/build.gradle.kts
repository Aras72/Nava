import java.io.File

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
}

android {
    namespace = "com.nava.app"
    compileSdk = 35
    buildToolsVersion = "35.0.0"

    defaultConfig {
        applicationId = "com.nava.app"
        minSdk = 26
        targetSdk = 35
        versionCode = 8
        versionName = "1.3.0"

        ndk {
            // Only 64-bit ARM (virtually every Android phone since 2019).
            abiFilters += listOf("arm64-v8a")
        }
    }

    signingConfigs {
        // Optional stable release key. When all four NAVA_* variables are present (the Android
        // workflow fills them from GitHub Actions secrets) every build is signed with the same
        // permanent key, so the in-app updater can install new versions in place over the old
        // one. Without them we fall back to the standard debug keystore, which still builds
        // and sideloads fine but changes on every CI runner (so an update needs one reinstall).
        val envStorePath = System.getenv("NAVA_KEYSTORE_PATH").orEmpty().trim()
        val envStorePass = System.getenv("NAVA_KEYSTORE_PASSWORD").orEmpty()
        val envAlias = System.getenv("NAVA_KEY_ALIAS").orEmpty().trim()
        val envKeyPass = System.getenv("NAVA_KEY_PASSWORD").orEmpty()
        val envStoreFile: File? = if (envStorePath.isEmpty()) null else File(envStorePath)
        if (envStoreFile != null && envStoreFile.isFile && envStorePass.isNotEmpty() && envAlias.isNotEmpty() && envKeyPass.isNotEmpty()) {
            create("release") {
                storeFile = envStoreFile
                storePassword = envStorePass
                keyAlias = envAlias
                keyPassword = envKeyPass
            }
        }
    }

    buildTypes {
        release {
            isMinifyEnabled = false
            isShrinkResources = false
            proguardFiles(
                getDefaultProguardFile("proguard-android-optimize.txt"),
                "proguard-rules.pro"
            )
            // Signed with the stable release key when configured (NAVA_* env vars), otherwise
            // with the standard Android debug keystore so the standalone APK can be sideloaded
            // directly (Settings -> Install unknown apps). No signing secrets are required.
            signingConfig = signingConfigs.findByName("release") ?: signingConfigs.getByName("debug")
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    kotlinOptions {
        jvmTarget = "17"
    }

    packaging {
        jniLibs {
            useLegacyPackaging = false
        }
    }

    testOptions {
        unitTests.isReturnDefaultValues = true
    }

    lint {
        abortOnError = false
        checkReleaseBuilds = false
    }
}

// No external runtime dependencies: plain Android framework views + the Rust JNI core.
// JVM unit tests use JUnit 4 and a real org.json (the android.jar stub throws on every call).
dependencies {
    testImplementation("junit:junit:4.13.2")
    testImplementation("org.json:json:20240303")
}
