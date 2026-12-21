plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
}

// Models are copied from ../../models (see scripts/fetch.sh) into generated
// assets; only the files the app actually loads are packaged.
val modelsRoot = rootProject.file("../models")
val targetAbis = (System.getenv("ABI") ?: "armeabi-v7a,arm64-v8a").split(",")
require(targetAbis.isNotEmpty() && targetAbis.all { it in setOf("armeabi-v7a", "arm64-v8a") })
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

    buildFeatures { buildConfig = true }

    defaultConfig {
        applicationId = "com.kotoba.ime"
        minSdk = 29
        targetSdk = 34
        versionCode = 3
        versionName = "0.2.0"

        resValue("string", "app_name", "Kotoba")
        resValue("string", "ime_name", "Kotoba voice")
        buildConfigField("boolean", "LOCAL_TOOLS", "false")
    }

    buildTypes {
        debug {
            applicationIdSuffix = ".smoke"
            ndk { abiFilters += if (System.getenv("KOTOBA_EMULATOR") == "1") listOf("x86_64") else targetAbis }
        }
        release {
            ndk { abiFilters += targetAbis }
            isMinifyEnabled = false
            // A production release is unsigned until signed by the owner.
        }
        create("personal") {
            initWith(getByName("release"))
            signingConfig = signingConfigs.getByName("debug")
            buildConfigField("boolean", "LOCAL_TOOLS", "true")
        }
        create("beta") {
            initWith(getByName("release"))
            applicationIdSuffix = ".beta"
            versionNameSuffix = "-beta2"
            resValue("string", "app_name", "Kotoba Beta")
            resValue("string", "ime_name", "Kotoba Beta voice")
            signingConfig = signingConfigs.getByName("debug")
        }
    }

    sourceSets["main"].assets.srcDir(genAssets)
    sourceSets["main"].assets.srcDir(layout.buildDirectory.dir("generated/replayAssets"))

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

val notices = tasks.register<Sync>("syncNotices") {
    from(rootProject.file("../LICENSE"), rootProject.file("../THIRD_PARTY.md"))
    from(rootProject.file("../vendor/transcribe-rs/LICENSE")) { rename { "transcribe-rs-LICENSE" } }
    into(genAssets.map { it.dir("notices") })
}
val replayAssets = tasks.register<Sync>("syncReplayAssets") {
    from(rootProject.file("../kotoba-core/tests/fixtures")) { include("fox.wav", "report.wav") }
    into(layout.buildDirectory.dir("generated/replayAssets"))
}
tasks.named("preBuild") { dependsOn(syncModels, notices, replayAssets) }
