# R8 rules for the release build.

# JNA (used by the UniFFI bindings) finds classes, fields and callbacks by reflection
# and from native code.
-keep class com.sun.jna.** { *; }
-keepclassmembers class * extends com.sun.jna.** { public *; }
-dontwarn java.awt.**

# UniFFI bindings: JNA structures, callback interfaces and the native library interface
# are reached by name from native code.
-keep class uniffi.nosnya_core.** { *; }

# rustls-platform-verifier: its Kotlin component is called from the Rust core over JNI.
-keep, includedescriptorclasses class org.rustls.platformverifier.** { *; }
