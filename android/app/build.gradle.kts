plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.plugin.compose")
}

val jniLibs = layout.buildDirectory.dir("core/jniLibs")

val buildCore = tasks.register<Exec>("buildCore") {
    description = "Builds the Rust core (crates/margin-android) for arm64."
    commandLine("bash", rootProject.file("build-core.sh").path, jniLibs.get().asFile.path)
    // Cargo knows what changed.
    outputs.upToDateWhen { false }
}

android {
    namespace = "dev.margin.app"
    compileSdk {
        version = release(37) { minorApiLevel = 1 }
    }

    defaultConfig {
        applicationId = "dev.margin.app"
        minSdk = 29
        targetSdk = 37
        versionCode = 2
        versionName = "0.1.1"
        ndk { abiFilters += "arm64-v8a" }
    }

    buildTypes {
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"))
            // A local build to try on a phone; a store release needs its own key.
            signingConfig = signingConfigs.getByName("debug")
        }
    }

    buildFeatures { compose = true }
    testOptions.unitTests.isIncludeAndroidResources = true
    sourceSets.getByName("main").jniLibs.directories.add(jniLibs.get().asFile.path)
}

// The tests run the same Rust core, built for this computer.
val buildHostCore = tasks.register<Exec>("buildHostCore") {
    description = "Builds the Rust core for the unit tests."
    workingDir = rootProject.file("..")
    commandLine("cargo", "build", "-p", "margin-android")
}
val cargoTarget = System.getenv("CARGO_TARGET_DIR") ?: rootProject.file("../target").path

tasks.withType<Test>().configureEach {
    dependsOn(buildHostCore)
    systemProperty("java.library.path", "$cargoTarget/debug")
}

tasks.named("preBuild") { dependsOn(buildCore) }

dependencies {
    implementation(platform("androidx.compose:compose-bom:2026.12.00"))
    implementation("androidx.compose.foundation:foundation")
    implementation("androidx.compose.ui:ui")
    implementation("androidx.activity:activity-compose:1.13.1")
    implementation("androidx.core:core-ktx:1.20.0")

    testImplementation("junit:junit:4.13.2")
    testImplementation("org.robolectric:robolectric:4.18.1")
    testImplementation("androidx.compose.ui:ui-test-junit4")
    debugImplementation("androidx.compose.ui:ui-test-manifest")
}
