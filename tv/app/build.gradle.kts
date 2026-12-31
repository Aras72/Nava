import java.io.File

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
}

android {
    namespace = "com.nava.tv"
    compileSdk = 35
    buildToolsVersion = "35.0.0"

    defaultConfig {
        applicationId = "com.nava.tv"
        minSdk = 24
        targetSdk = 35
        versionCode = 2
        versionName = "1.0.1"
    }

    signingConfigs {
        // Same optional stable release key as the phone app (NAVA_* variables from the Android
        // workflow secret set). Without them the APK falls back to the standard debug keystore
        // and still sideloads fine (only the signing key differs between local builds).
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
            signingConfig = signingConfigs.findByName("release") ?: signingConfigs.getByName("debug")
        }
    }

    buildFeatures {
        // BuildConfig.VERSION_NAME is used by the in-app updater (TvUpdater).
        buildConfig = true
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    kotlinOptions {
        jvmTarget = "17"
    }

    testOptions {
        unitTests.isReturnDefaultValues = true
    }

    lint {
        abortOnError = true
        checkReleaseBuilds = false
    }
}

dependencies {
    // Only dependency: tiny pure-Java QR encoder for the "Send from phone" QR code (~250 KB).
    implementation("com.google.zxing:core:3.5.3")

    testImplementation("junit:junit:4.13.2")
    testImplementation("org.json:json:20240303")
}
