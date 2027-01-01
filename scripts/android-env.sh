# Sourced by the Android scripts: SDK, NDK (the newest installed) and JDK 21.
export ANDROID_HOME="${ANDROID_HOME:-$HOME/Library/Android/sdk}"
if [ -z "${ANDROID_NDK_HOME:-}" ]; then
  ANDROID_NDK_HOME="$ANDROID_HOME/ndk/$(ls "$ANDROID_HOME/ndk" | sort -V | tail -1)"
  export ANDROID_NDK_HOME
fi
if [ -z "${JAVA_HOME:-}" ] || ! "$JAVA_HOME/bin/java" -version 2>&1 | grep -q '"21'; then
  export JAVA_HOME="$HOME/Library/Java/JavaVirtualMachines/jbr-21.0.4/Contents/Home"
fi
# cargo ndk for the phones' CPU. libsodium's configure takes `ar` and `ranlib` from PATH;
# those of macOS write another archive format, without an index of the symbols (rustc warns
# of it, and an app built that way has died at its start). So the ones of the NDK are named.
# A library built before keeps its format: cargo clean -p libsodium-sys-stable.
ndk_cargo() {
  local bin
  bin=$(echo "$ANDROID_NDK_HOME"/toolchains/llvm/prebuilt/*/bin)
  AR="$bin/llvm-ar" RANLIB="$bin/llvm-ranlib" cargo ndk -t arm64-v8a -P 29 "$@"
}
