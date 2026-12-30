plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
}

android {
    namespace = "app.suileaf"
    compileSdk = 36
    val suppliedNdk = System.getenv("ANDROID_NDK_HOME")
    ndkVersion = "27.2.12479018"
    if (!suppliedNdk.isNullOrBlank()) ndkPath = suppliedNdk

    defaultConfig {
        applicationId = "app.suileaf"
        minSdk = 30
        targetSdk = 36
        versionCode = 2
        versionName = "0.1.1"
        ndk { abiFilters += "arm64-v8a" }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    buildTypes {
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
        }
    }
    packaging { jniLibs.useLegacyPackaging = false }
}

kotlin { jvmToolchain(17) }
dependencies {
    testImplementation("junit:junit:4.13.2")
    // Android's local test stubs do not implement org.json.
    testImplementation("org.json:json:20240303")
}

// Share only the reviewed catalog with the native clients. Do not package
// unrelated repository assets, even if more files are added later.
val catalog = rootProject.layout.projectDirectory.file("../../assets/emoji.tsv")
val iconAssets = layout.buildDirectory.dir("generated/noteIcons")
val prepareNoteIcons = tasks.register<Sync>("prepareNoteIcons") {
    inputs.file(catalog)
    from(catalog)
    into(iconAssets)
}
android.sourceSets.getByName("main").assets.srcDir(iconAssets)
tasks.named("preBuild").configure { dependsOn(prepareNoteIcons) }

// Use Cargo's own dependency tracking, including changes in workspace crates.
for (profile in listOf("debug", "release")) {
    val generated = layout.buildDirectory.dir("generated/jniLibs/$profile")
    val variant = profile.replaceFirstChar { it.uppercase() }
    val nativeBuild = tasks.register<Exec>("build${variant}Rust") {
        workingDir(rootProject.projectDir)
        commandLine("bash", "./build-jni.sh", profile, generated.get().asFile.absolutePath)
    }
    android.sourceSets.getByName(profile).jniLibs.srcDir(generated)
    tasks.matching { it.name == "merge${variant}JniLibFolders" }.configureEach { dependsOn(nativeBuild) }
}
