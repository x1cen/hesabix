# Keep JNI bridge methods called from Rust libhesabix_android_ffi.so
-keep class ir.hesabix.app.bridge.HesabixNativeBridge {
    native <methods>;
    *;
}
