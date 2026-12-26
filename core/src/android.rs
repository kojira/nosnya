//! Android only: the app hands its Context to the TLS verifier once at startup
//! (`io.kojira.nosnya.NativeInit.initTls(context)`), before the engine connects.
//! rustls-platform-verifier then asks Android's trust manager about certificates.

use jni::errors::ThrowRuntimeExAndDefault;
use jni::jni_mangle;
use jni::objects::{JClass, JObject};
use jni::EnvUnowned;

#[jni_mangle("io.kojira.nosnya.NativeInit")]
pub fn init_tls<'caller>(mut unowned_env: EnvUnowned<'caller>, _class: JClass<'caller>, context: JObject<'caller>) {
    unowned_env
        .with_env(|env| rustls_platform_verifier::android::init_with_env(env, context))
        .resolve::<ThrowRuntimeExAndDefault>();
}
