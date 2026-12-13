// Packages the Rust library (built with cargo-ndk into src/main/jniLibs) into an APK.
// Use ../scripts/build-android.sh to build everything in one step.

plugins {
    id("com.android.application")
}

android {
    namespace = "com.androettop.parasync"
    compileSdk = 34

    defaultConfig {
        applicationId = "com.androettop.parasync"
        minSdk = 26
        targetSdk = 34
        versionCode = 7000
        versionName = "0.7.0"
        ndk { abiFilters += listOf("arm64-v8a") }
        manifestPlaceholders["nativeLibraryName"] = "parasync"
    }

    signingConfigs {
        // Optional release signing through environment variables.
        create("release") {
            val store = System.getenv("PARASYNC_KEYSTORE")
            if (store != null) {
                storeFile = file(store)
                storePassword = System.getenv("PARASYNC_KEYSTORE_PASSWORD")
                keyAlias = System.getenv("PARASYNC_KEY_ALIAS")
                keyPassword = System.getenv("PARASYNC_KEY_PASSWORD")
            }
        }
    }

    buildTypes {
        release {
            isMinifyEnabled = false
            signingConfig = if (System.getenv("PARASYNC_KEYSTORE") != null)
                signingConfigs.getByName("release")
            else
                signingConfigs.getByName("debug")
        }
        create("preview") {
            initWith(getByName("release"))
            applicationIdSuffix = ".preview"
            versionNameSuffix = "-preview"
            signingConfig = signingConfigs.getByName("debug")
            matchingFallbacks += listOf("release")
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_1_8
        targetCompatibility = JavaVersion.VERSION_1_8
    }

    sourceSets {
        getByName("main") { jniLibs.srcDirs("src/main/jniLibs") }
    }

    lint {
        abortOnError = false
        checkReleaseBuilds = false
    }
}

