use ferropy_runtime as rt;

mod ffi {
    include!(env!("FERROPY_ABI_SUPPORT"));

    pub unsafe extern "C" fn fail(result: *mut f64, error: *mut AbiError) -> u32 {
        unsafe { invoke(result, error, || panic!("native panic")) }
    }

    pub unsafe extern "C" fn unicode(result: *mut f64, error: *mut AbiError) -> u32 {
        unsafe { invoke(result, error, || Err(Failure::Conversion("éé".to_owned()))) }
    }

    pub unsafe extern "C" fn succeed(result: *mut f64, error: *mut AbiError) -> u32 {
        unsafe { invoke(result, error, || Ok(42.0)) }
    }

    pub unsafe extern "C" fn echo_text(result: *mut AbiString, error: *mut AbiError) -> u32 {
        unsafe { invoke(result, error, || Ok("ab".to_owned())) }
    }

    pub unsafe extern "C" fn take_string(result: *mut AbiString, error: *mut AbiError) -> u32 {
        unsafe { invoke(result, error, || take()) }
    }

    pub unsafe extern "C" fn optional_float(
        present: bool,
        has: *mut bool,
        result: *mut f64,
        error: *mut AbiError,
    ) -> u32 {
        unsafe { invoke(OptionalOutput(has, result), error, || Ok(present.then_some(42.0))) }
    }

    pub unsafe extern "C" fn optional_text(
        present: bool,
        has: *mut bool,
        result: *mut AbiString,
        error: *mut AbiError,
    ) -> u32 {
        unsafe {
            invoke(OptionalOutput(has, result), error, || {
                Ok(present.then(|| "ab".to_owned()))
            })
        }
    }
}

use std::ffi::{CStr, c_char};
use std::mem::MaybeUninit;
use std::ptr;

#[test]
fn panic_stays_inside_the_abi() {
    let mut buffer: [c_char; 64] = [0; 64];
    let mut error = ffi::AbiError {
        buffer: buffer.as_mut_ptr(),
        capacity: buffer.len(),
        required: 0,
    };
    let mut value = 123.5;
    assert_eq!(unsafe { ffi::fail(&mut value, &mut error) }, ffi::ABI_PANIC);
    assert_eq!(value, 123.5);
    assert_eq!(
        unsafe { CStr::from_ptr(error.buffer) }.to_bytes(),
        b"native panic"
    );
    assert_eq!(error.required, b"native panic\0".len());
}

#[test]
fn output_fields_can_start_uninitialized() {
    let mut buffer: [c_char; 64] = [0; 64];
    let mut error = MaybeUninit::<ffi::AbiError>::uninit();
    let error = error.as_mut_ptr();
    unsafe {
        ptr::addr_of_mut!((*error).buffer).write(buffer.as_mut_ptr());
        ptr::addr_of_mut!((*error).capacity).write(buffer.len());
    }
    let mut value = MaybeUninit::<f64>::uninit();
    assert_eq!(
        unsafe { ffi::succeed(value.as_mut_ptr(), error) },
        ffi::ABI_OK
    );
    assert_eq!(unsafe { value.assume_init() }, 42.0);
    assert_eq!(unsafe { (*error).required }, 0);
    assert_eq!(buffer[0], 0);
}

#[test]
fn invalid_outputs_do_not_call_native_code() {
    assert_eq!(
        unsafe { ffi::fail(ptr::null_mut(), ptr::null_mut()) },
        ffi::ABI_INVALID_ARGUMENT,
    );
    let mut error = ffi::AbiError {
        buffer: ptr::null_mut(),
        capacity: 1,
        required: 0,
    };
    let mut value = 123.5;
    assert_eq!(
        unsafe { ffi::fail(&mut value, &mut error) },
        ffi::ABI_INVALID_ARGUMENT
    );
    assert_eq!(value, 123.5);
}

#[test]
fn error_truncation_preserves_utf8() {
    for capacity in 0..=6 {
        let mut buffer: [c_char; 8] = [33; 8];
        let mut error = ffi::AbiError { buffer: buffer.as_mut_ptr(), capacity, required: 0 };
        let mut value = 123.5;
        assert_eq!(unsafe { ffi::unicode(&mut value, &mut error) }, ffi::ABI_CONVERSION_ERROR);
        assert_eq!(value, 123.5);
        assert_eq!(error.required, 5);
        assert_eq!(buffer[capacity], 33);
        if capacity > 0 {
            let bytes = unsafe { CStr::from_ptr(buffer.as_ptr()) }.to_bytes();
            let length = "éé".floor_char_boundary(capacity - 1);
            assert_eq!(bytes, &"éé".as_bytes()[..length]);
        }
    }
}

#[test]
fn string_output_can_start_uninitialized() {
    let mut buffer: [c_char; 8] = [0; 8];
    let mut result = MaybeUninit::<ffi::AbiString>::uninit();
    let result = result.as_mut_ptr();
    unsafe {
        ptr::addr_of_mut!((*result).buffer).write(buffer.as_mut_ptr());
        ptr::addr_of_mut!((*result).capacity).write(buffer.len());
    }
    assert_eq!(unsafe { ffi::echo_text(result, ptr::null_mut()) }, ffi::ABI_OK);
    assert_eq!(unsafe { (*result).required }, 3);
    assert_eq!(
        unsafe { CStr::from_ptr(buffer.as_ptr()) }.to_bytes(),
        b"ab"
    );
}

#[test]
fn short_string_is_kept_until_taken() {
    let mut buffer: [c_char; 2] = [0; 2];
    let mut result = ffi::AbiString {
        buffer: buffer.as_mut_ptr(),
        capacity: buffer.len(),
        required: 0,
    };
    assert_eq!(
        unsafe { ffi::echo_text(&mut result, ptr::null_mut()) },
        ffi::ABI_BUFFER_TOO_SMALL
    );
    assert_eq!(result.required, 3);
    let mut buffer: [c_char; 8] = [0; 8];
    let mut result = ffi::AbiString {
        buffer: buffer.as_mut_ptr(),
        capacity: buffer.len(),
        required: 0,
    };
    assert_eq!(unsafe { ffi::take_string(&mut result, ptr::null_mut()) }, ffi::ABI_OK);
    assert_eq!(result.required, 3);
    assert_eq!(
        unsafe { CStr::from_ptr(buffer.as_ptr()) }.to_bytes(),
        b"ab"
    );
    assert_eq!(
        unsafe { ffi::take_string(&mut result, ptr::null_mut()) },
        ffi::ABI_INVALID_ARGUMENT
    );
}

#[test]
fn optional_output_writes_the_flag_only_when_present() {
    let mut has = MaybeUninit::<bool>::uninit();
    let mut value = 5.0_f64;
    assert_eq!(
        unsafe { ffi::optional_float(false, has.as_mut_ptr(), &mut value, ptr::null_mut()) },
        ffi::ABI_OK
    );
    assert!(!unsafe { has.assume_init() });
    assert_eq!(value, 5.0);
    assert_eq!(
        unsafe { ffi::optional_float(true, has.as_mut_ptr(), &mut value, ptr::null_mut()) },
        ffi::ABI_OK
    );
    assert!(unsafe { has.assume_init() });
    assert_eq!(value, 42.0);
}

#[test]
fn optional_output_rejects_a_null_flag_before_python_runs() {
    let mut value = 5.0_f64;
    let mut message: [c_char; 128] = [0; 128];
    let mut error = ffi::AbiError {
        buffer: message.as_mut_ptr(),
        capacity: message.len(),
        required: 0,
    };
    assert_eq!(
        unsafe { ffi::optional_float(true, ptr::null_mut(), &mut value, &mut error) },
        ffi::ABI_INVALID_ARGUMENT
    );
    assert_eq!(value, 5.0);
    assert_eq!(
        unsafe { CStr::from_ptr(message.as_ptr()) }.to_bytes(),
        b"the has_result pointer must not be null"
    );
}

#[test]
fn absent_optional_string_leaves_the_result_untouched() {
    let mut buffer: [c_char; 8] = [b'!' as c_char; 8];
    let mut has = true;
    let mut result = ffi::AbiString {
        buffer: buffer.as_mut_ptr(),
        capacity: buffer.len(),
        required: 77,
    };
    assert_eq!(
        unsafe { ffi::optional_text(false, &mut has, &mut result, ptr::null_mut()) },
        ffi::ABI_OK
    );
    assert!(!has);
    assert_eq!(result.required, 77);
    assert!(buffer.iter().all(|&byte| byte == b'!' as c_char));
}

#[test]
fn short_optional_string_sets_the_flag_and_keeps_the_text() {
    let mut buffer: [c_char; 2] = [0; 2];
    let mut has = false;
    let mut result = ffi::AbiString {
        buffer: buffer.as_mut_ptr(),
        capacity: buffer.len(),
        required: 0,
    };
    assert_eq!(
        unsafe { ffi::optional_text(true, &mut has, &mut result, ptr::null_mut()) },
        ffi::ABI_BUFFER_TOO_SMALL
    );
    assert!(has);
    assert_eq!(result.required, 3);
    let mut buffer: [c_char; 8] = [0; 8];
    let mut result = ffi::AbiString {
        buffer: buffer.as_mut_ptr(),
        capacity: buffer.len(),
        required: 0,
    };
    assert_eq!(
        unsafe { ffi::take_string(&mut result, ptr::null_mut()) },
        ffi::ABI_OK
    );
    assert_eq!(
        unsafe { CStr::from_ptr(buffer.as_ptr()) }.to_bytes(),
        b"ab"
    );
}
