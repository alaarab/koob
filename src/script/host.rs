//! What the runtime can't do by itself in a browser, and what C does differently on Windows.
use std::ffi::c_char;

/// The shortest digits that read back as the same number, laid out as JavaScript does.
fn text(x: f64, single: bool) -> String {
    if x.is_nan() {
        return "NaN".into();
    }
    if x.is_infinite() {
        return if x < 0.0 { "-Infinity" } else { "Infinity" }.into();
    }
    if x == 0.0 {
        return "0".into();
    }
    let mut e = if single { format!("{:e}", x as f32) } else { format!("{x:e}") };
    // In the middle between two texts Rust takes the upper one, and JavaScript and C the even one.
    // Right below a power of two the nearest digits can read back as another number, so those stay.
    let after = e.bytes().take_while(|b| *b != b'e').filter(u8::is_ascii_digit).count() - 1;
    let near = format!("{x:.after$e}");
    if if single { near.parse() == Ok(x as f32) } else { near.parse() == Ok(x) } {
        e = near;
    }
    let (digits, exp) = e.split_once('e').unwrap();
    let exp: i32 = exp.parse().unwrap();
    let (sign, digits) = digits.strip_prefix('-').map_or(("", digits), |d| ("-", d));
    let digits = digits.replace('.', "");
    let n = digits.len() as i32;
    let whole = if single { 16777216.0 } else { 1e15 };
    let body = if x.abs() < whole && x == x.trunc() {
        format!("{}", x.abs() as i64)
    } else if !(-6..21).contains(&exp) {
        let rest = if n > 1 { format!(".{}", &digits[1..]) } else { String::new() };
        format!("{}{rest}e{exp:+}", &digits[..1])
    } else if exp < 0 {
        format!("0.{}{digits}", "0".repeat(-exp as usize - 1))
    } else if n > exp + 1 {
        format!("{}.{}", &digits[..exp as usize + 1], &digits[exp as usize + 1..])
    } else {
        digits.clone() + &"0".repeat((exp + 1 - n) as usize)
    };
    format!("{sign}{body}")
}

/// `out` has room for 64 bytes.
#[no_mangle]
unsafe extern "C" fn host_float_text(x: f64, out: *mut c_char, single: i32) -> i32 {
    let s = text(x, single != 0);
    std::ptr::copy_nonoverlapping(s.as_ptr(), out as *mut u8, s.len());
    s.len() as i32
}
/// The runtime made sure that this is a number.
#[no_mangle]
unsafe extern "C" fn host_parse_float(s: *const u8, len: i64) -> f64 {
    std::str::from_utf8(std::slice::from_raw_parts(s, len as usize)).ok().and_then(|s| s.parse().ok()).unwrap_or(0.0)
}

#[cfg(all(target_family = "wasm", target_os = "unknown"))]
mod browser {
    use crate::script::{Call, Run};
    use std::cell::Cell;
    use wasm_bindgen::{prelude::Closure, JsCast, JsValue};

    #[no_mangle]
    extern "C" fn host_now() -> f64 {
        js_sys::Date::now()
    }
    #[no_mangle]
    extern "C" fn host_random() -> f64 {
        js_sys::Math::random()
    }

    type Next = (Call, *const i64, *mut i64, *mut Run);
    thread_local! {
        static NEXT: Cell<Option<Next>> = const { Cell::new(None) };
        static RUN: js_sys::Function = Closure::<dyn Fn()>::new(|| {
            let (f, args, result, run) = NEXT.take().unwrap();
            f(args, result, run);
        }).into_js_value().unchecked_into();
        static NOTHING: js_sys::Array = js_sys::Array::new();
    }
    /// Only JavaScript can end several functions at once here, so the call goes through it.
    /// That also ends a function that calls itself forever.
    #[no_mangle]
    extern "C" fn host_guard(f: Call, args: *const i64, result: *mut i64, run: *mut Run) -> i32 {
        NEXT.set(Some((f, args, result, run)));
        RUN.with(|run| NOTHING.with(|none| js_sys::Reflect::apply(run, &JsValue::UNDEFINED, none))).is_err() as i32
    }
    #[no_mangle]
    extern "C" fn host_throw() -> ! {
        wasm_bindgen::throw_str("the code failed")
    }
    #[no_mangle]
    unsafe extern "C" fn host_print(s: *const u8, len: i64) {
        #[wasm_bindgen::prelude::wasm_bindgen]
        extern "C" {
            #[wasm_bindgen(js_namespace = console)]
            fn log(s: &str);
        }
        log(&String::from_utf8_lossy(std::slice::from_raw_parts(s, len as usize)));
    }
}

/// Without JavaScript, a failure ends the whole program.
#[cfg(all(target_family = "wasm", not(target_os = "unknown")))]
mod alone {
    use crate::script::{Call, Run};

    #[no_mangle]
    extern "C" fn host_now() -> f64 {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_millis() as f64)
    }
    #[no_mangle]
    extern "C" fn host_random() -> f64 {
        use std::hash::{BuildHasher, Hasher};
        (std::hash::RandomState::new().build_hasher().finish() >> 11) as f64 / (1u64 << 53) as f64
    }
    #[no_mangle]
    extern "C" fn host_guard(f: Call, args: *const i64, result: *mut i64, run: *mut Run) -> i32 {
        f(args, result, run);
        0
    }
    #[no_mangle]
    extern "C" fn host_throw() -> ! {
        std::process::abort()
    }
    #[no_mangle]
    unsafe extern "C" fn host_print(s: *const u8, len: i64) {
        println!("{}", String::from_utf8_lossy(std::slice::from_raw_parts(s, len as usize)));
    }
}
