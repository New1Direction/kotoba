plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
}

// Models are copied from ../../models (see scripts/fetch.sh) into generated
// assets; only the files the app actually loads are packaged.
val modelsRoot = rootProject.file("../models")
val genAssets = layout.buildDirectory.dir("generated/kotobaAssets")
val syncModels by tasks.registering(Sync::class) {
    from(modelsRoot) {
        include("silero_vad_v4.onnx")
        include("moonshine-tiny-streaming-en-f32/**")
    }
    from(modelsRoot.resolve("moonshine-tiny")) {
        include("tokenizer.json", "encoder_model.onnx", "decoder_model_merged.onnx")
        into("moonshine-tiny-fp32")
    }
    into(genAssets.map { it.dir("models") })
}

android {
    namespace = "com.kotoba.ime"
    compileSdk = 34

    defaultConfig {
        applicationId = "com.kotoba.ime"
        minSdk = 29
        targetSdk = 34
        versionCode = 1
        versionName = "0.1.0"
        ndk { abiFilters += listOf("armeabi-v7a") }
    }

    buildTypes {
        release {
            isMinifyEnabled = false
            // personal sideload build: sign with the local debug key
            signingConfig = signingConfigs.getByName("debug")
        }
    }

    sourceSets["main"].assets.srcDir(genAssets)

    androidResources {
        // copy models straight out of the APK without inflating
        noCompress += listOf("onnx", "ort", "json", "bin")
    }

    packaging {
        // extract .so files to nativeLibraryDir so ORT_DYLIB_PATH can point at
        // a real file for libonnxruntime.so
        jniLibs { useLegacyPackaging = true }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    kotlinOptions { jvmTarget = "17" }
}

tasks.named("preBuild") { dependsOn(syncModels) }
