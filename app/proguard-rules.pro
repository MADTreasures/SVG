# JNI: native method names and the progress callback are looked up by name.
-keepclasseswithmembernames,includedescriptorclasses class * {
    native <methods>;
}
-keep class com.madtreasures.vektor.engine.VektorEngine { *; }
-keep interface com.madtreasures.vektor.engine.ProgressListener { *; }
-keepclassmembers class * implements com.madtreasures.vektor.engine.ProgressListener {
    boolean onProgress(float);
}
# JavaScript interface of the preview
-keepclassmembers class * {
    @android.webkit.JavascriptInterface <methods>;
}
