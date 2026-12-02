plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
    id("org.jetbrains.kotlin.plugin.compose")
}

android {
    namespace = "com.madtreasures.vektor"
    compileSdk = 36
    ndkVersion = "28.2.13676358"

    defaultConfig {
        applicationId = "com.madtreasures.vektor"
        minSdk = 28
        targetSdk = 36
        versionCode = 1
        versionName = "1.0.0"
        // The engine is built for 64-bit ARM only (Snapdragon 8 Elite class devices).
        ndk { abiFilters += "arm64-v8a" }
    }

    signingConfigs {
        // Fixed key for side-loaded builds, so that every build (local or CI) can be
        // installed over the previous one. It is NOT a secret. Use your own key
        // (VEKTOR_KEYSTORE* environment variables) before publishing to a store.
        create("sideload") {
            val custom = System.getenv("VEKTOR_KEYSTORE")
            if (custom != null) {
                storeFile = file(custom)
                storePassword = System.getenv("VEKTOR_KEYSTORE_PASSWORD")
                keyAlias = System.getenv("VEKTOR_KEY_ALIAS")
                keyPassword = System.getenv("VEKTOR_KEY_PASSWORD")
            } else {
                storeFile = file("sideload.keystore")
                storePassword = "vektor-sideload"
                keyAlias = "vektor"
                keyPassword = "vektor-sideload"
            }
        }
    }

    buildTypes {
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
            signingConfig = signingConfigs.getByName("sideload")
        }
        debug {
            signingConfig = signingConfigs.getByName("sideload")
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    buildFeatures { compose = true }
    packaging {
        resources.excludes += "/META-INF/{AL2.0,LGPL2.1}"
        jniLibs.useLegacyPackaging = false
    }
    testOptions {
        unitTests.isReturnDefaultValues = true
        unitTests.isIncludeAndroidResources = true
    }
}

kotlin {
    compilerOptions { jvmTarget.set(org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_17) }
}

dependencies {
    val composeBom = platform("androidx.compose:compose-bom:2026.01.00")
    implementation(composeBom)
    implementation("androidx.core:core-ktx:1.17.0")
    implementation("androidx.activity:activity-compose:1.12.2")
    implementation("androidx.lifecycle:lifecycle-viewmodel-compose:2.10.0")
    implementation("androidx.lifecycle:lifecycle-runtime-compose:2.10.0")
    implementation("androidx.compose.ui:ui")
    implementation("androidx.compose.ui:ui-tooling-preview")
    implementation("androidx.compose.foundation:foundation")
    implementation("androidx.compose.material3:material3")
    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-android:1.10.2")
    debugImplementation("androidx.compose.ui:ui-tooling")

    testImplementation("junit:junit:4.13.2")
    // JVM screenshot tests of the Compose UI (Robolectric + Roborazzi)
    testImplementation(composeBom)
    testImplementation("androidx.compose.ui:ui-test-junit4")
    testImplementation("org.robolectric:robolectric:4.16")
    testImplementation("io.github.takahirom.roborazzi:roborazzi:1.50.0")
    testImplementation("io.github.takahirom.roborazzi:roborazzi-compose:1.50.0")
    debugImplementation("androidx.compose.ui:ui-test-manifest")
}

// ---------------------------------------------------------------------------
// Rust engine: cross-compiled with cargo-ndk into src/main/jniLibs before the
// Android build, and for the host JVM so the JNI bridge can be unit tested.

val engineDir = rootProject.file("engine")
val jniLibsDir = layout.projectDirectory.dir("src/main/jniLibs")

val cargoNdkBuild = tasks.register<Exec>("cargoNdkBuild") {
    group = "build"
    description = "Builds the Rust vectorization engine for Android (arm64-v8a)."
    workingDir = engineDir
    inputs.dir(File(engineDir, "src"))
    inputs.file(File(engineDir, "Cargo.toml"))
    inputs.file(File(engineDir, "Cargo.lock"))
    inputs.dir(File(engineDir, ".cargo"))
    outputs.dir(jniLibsDir)
    val ndkDir = androidComponents.sdkComponents.ndkDirectory
    doFirst { environment("ANDROID_NDK_HOME", ndkDir.get().asFile.absolutePath) }
    commandLine("cargo", "ndk", "-t", "arm64-v8a", "--platform", "28", "-o", jniLibsDir.asFile.absolutePath, "build", "--release", "--features", "jni")
}

val cargoHostBuild = tasks.register<Exec>("cargoHostBuild") {
    group = "build"
    description = "Builds the Rust engine for the host JVM (used by unit tests)."
    workingDir = engineDir
    inputs.dir(File(engineDir, "src"))
    inputs.file(File(engineDir, "Cargo.toml"))
    outputs.dir(File(engineDir, "target/release"))
    commandLine("cargo", "build", "--release", "--features", "jni")
}

tasks.named("preBuild") { dependsOn(cargoNdkBuild) }

tasks.withType<Test>().configureEach {
    dependsOn(cargoHostBuild)
    systemProperty("java.library.path", File(engineDir, "target/release").absolutePath)
    // ScreenshotTest writes its PNGs to app/build/screens
    systemProperty("roborazzi.test.record", "true")
    maxHeapSize = "2g"
}
