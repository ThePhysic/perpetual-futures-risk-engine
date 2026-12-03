use serde::{Deserialize, Serialize};
use std::ffi::{c_char, c_int, c_void, CStr};
use std::ptr::NonNull;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[repr(C)]
pub struct Fill {
    pub maker: u64,
    pub order: u64,
    pub price: i64,
    pub quantity: i64,
}

type Callback = extern "C" fn(*mut c_void, *const Fill, usize) -> c_int;
extern "C" {
    fn book_new() -> *mut c_void;
    fn book_delete(handle: *mut c_void);
    fn book_command(
        handle: *mut c_void,
        command: u64,
        account: u64,
        order: u64,
        qty: i64,
        price: i64,
        cancel: c_int,
        ioc: c_int,
        context: *mut c_void,
        authorize: Callback,
        reason: *mut c_char,
        capacity: usize,
    ) -> c_int;
}

pub struct Book(NonNull<c_void>);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Order {
    pub market: u64,
    pub account: u64,
    pub order: u64,
    pub qty: i64,
    pub limit: i64,
    #[serde(default)]
    pub reduce_only: bool,
}

extern "C" fn call<F>(ctx: *mut c_void, ptr: *const Fill, len: usize) -> c_int
where
    F: FnMut(&[Fill]) -> bool,
{
    // C++ calls synchronously once with a live contiguous vector and exclusive
    // context. An empty std::vector is allowed to have a null data pointer.
    let callback = unsafe { &mut *ctx.cast::<F>() };
    let fills = if len == 0 {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(ptr, len) }
    };
    callback(fills).into()
}

impl Book {
    pub fn new() -> Result<Self, String> {
        NonNull::new(unsafe { book_new() })
            .map(Self)
            .ok_or_else(|| "native book allocation failed".into())
    }

    pub fn execute<F>(
        &mut self,
        id: u64,
        order: Order,
        cancel: bool,
        ioc: bool,
        mut callback: F,
    ) -> Result<(), String>
    where
        F: FnMut(&[Fill]) -> bool,
    {
        if order.qty == i64::MIN {
            return Err("quantity out of range".into());
        }
        let mut reason = [0 as c_char; 64];
        let status = unsafe {
            book_command(
                self.0.as_ptr(),
                id,
                order.account,
                order.order,
                order.qty,
                order.limit,
                cancel.into(),
                ioc.into(),
                (&mut callback as *mut F).cast(),
                call::<F>,
                reason.as_mut_ptr(),
                reason.len(),
            )
        };
        match status {
            1 => Ok(()),
            0 => Err(unsafe { CStr::from_ptr(reason.as_ptr()) }
                .to_string_lossy()
                .into_owned()),
            // An exceptional allocation failure may have consumed sequence/identity.
            // Never acknowledge further writes on uncertain process-local state.
            _ => std::process::abort(),
        }
    }
}
impl Drop for Book {
    fn drop(&mut self) {
        unsafe { book_delete(self.0.as_ptr()) }
    }
}
