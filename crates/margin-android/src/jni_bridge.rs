//! The one JNI entry point: `Core.call(op: ByteArray, args: ByteArray)`.
//!
//! Strings cross as UTF-8 byte arrays. An error or a panic becomes a Java
//! exception; unwinding never crosses into the VM.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{LazyLock, Mutex, PoisonError};

use jni::JNIEnv;
use jni::objects::{JByteArray, JClass};
use jni::sys::jbyteArray;

use crate::core::Core;

static CORE: LazyLock<Mutex<Core>> = LazyLock::new(|| Mutex::new(Core::new()));

fn run(
    env: &mut JNIEnv<'_>,
    op: &JByteArray<'_>,
    args: &JByteArray<'_>,
) -> Result<Vec<u8>, String> {
    let bytes = |array| env.convert_byte_array(array).map_err(|err| err.to_string());
    let op = String::from_utf8(bytes(op)?).map_err(|err| err.to_string())?;
    let args = serde_json::from_slice(&bytes(args)?).map_err(|err| err.to_string())?;
    // `Core` holds no state a panic could leave half-written.
    let mut core = CORE.lock().unwrap_or_else(PoisonError::into_inner);
    let result = core.call(&op, &args)?;
    serde_json::to_vec(&result).map_err(|err| err.to_string())
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_margin_app_Core_nativeCall<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    op: JByteArray<'local>,
    args: JByteArray<'local>,
) -> jbyteArray {
    let result = catch_unwind(AssertUnwindSafe(|| run(&mut env, &op, &args)))
        .unwrap_or_else(|_| Err("the core panicked".to_owned()))
        .and_then(|bytes| {
            env.byte_array_from_slice(&bytes)
                .map_err(|err| err.to_string())
        });
    match result {
        Ok(array) => array.into_raw(),
        Err(message) => {
            // Fails only when an exception is already pending.
            let _ = env.throw_new("java/lang/IllegalStateException", message);
            std::ptr::null_mut()
        }
    }
}
