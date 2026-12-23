plugins {
    id("com.android.application")
}

android {
    namespace = "org.terrariarust.app"
    compileSdk = 35

    defaultConfig {
        applicationId = "org.terrariarust.app"
        minSdk = 26
        targetSdk = 35
        versionCode = 1
        versionName = "0.1.0"

        ndk {
            abiFilters += listOf("arm64-v8a")
        }
    }

    // NativeActivity loads libtr_app.so via meta-data android.app.lib_name = "tr_app".
    sourceSets["main"].jniLibs.srcDirs("src/main/jniLibs")

    buildTypes {
        getByName("debug") {
            isDebuggable = true
            isJniDebuggable = true
            isMinifyEnabled = false
        }
        getByName("release") {
            isDebuggable = false
            isJniDebuggable = false
            isMinifyEnabled = false
            isShrinkResources = false
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    buildFeatures {
        buildConfig = false
    }

    packaging {
        jniLibs {
            // Load libtr_app.so directly from the APK on Android 6.0+.
            useLegacyPackaging = false
        }
    }

    lint {
        abortOnError = true
        checkReleaseBuilds = true
    }
}
