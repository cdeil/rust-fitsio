#![cfg(feature = "fitsio-src")]

use fitsio_sys::{
    ffvers, fits_hcompress, fits_hcompress64, fits_hdecompress, fits_hdecompress64,
    fits_is_reentrant, LONGLONG,
};
use std::os::raw::{c_char, c_int, c_long};

#[test]
fn bundled_cfitsio_version_and_thread_safety() {
    // ffvers encodes the version as major.minor (two digits), then micro.
    assert!((unsafe { ffvers(&mut 0.0) } - 4.08).abs() < 0.00001);
    assert_eq!(unsafe { fits_is_reentrant() }, 1);
}

#[test]
fn bundled_hcompress_round_trip() {
    const WIDTH: c_int = 8;
    const HEIGHT: c_int = 6;
    const PIXELS: usize = (WIDTH * HEIGHT) as usize;
    let input = std::array::from_fn::<_, PIXELS, _>(|index| index as c_int * 12 - 91);
    let mut compressed = [0u8; 4096];
    let mut nbytes = compressed.len() as c_long;
    let (mut width, mut height, mut scale, mut status) = (0, 0, 0, 0);

    let mut decoded = [0; PIXELS];
    let mut to_compress = input;
    unsafe {
        fits_hcompress(
            to_compress.as_mut_ptr(),
            WIDTH,
            HEIGHT,
            0,
            compressed.as_mut_ptr() as *mut c_char,
            &mut nbytes,
            &mut status,
        );
        assert_eq!(status, 0);
        fits_hdecompress(
            compressed.as_mut_ptr(),
            nbytes,
            0,
            decoded.as_mut_ptr(),
            PIXELS as c_int,
            &mut width,
            &mut height,
            &mut scale,
            &mut status,
        );
    }
    assert_eq!(status, 0);
    assert_eq!((width, height, scale), (WIDTH, HEIGHT, 0));
    assert_eq!(decoded, input);

    let mut wide_input = input.map(LONGLONG::from);
    let mut wide_decoded = [0; PIXELS];
    nbytes = compressed.len() as c_long;
    unsafe {
        fits_hcompress64(
            wide_input.as_mut_ptr(),
            WIDTH,
            HEIGHT,
            0,
            compressed.as_mut_ptr() as *mut c_char,
            &mut nbytes,
            &mut status,
        );
        assert_eq!(status, 0);
        fits_hdecompress64(
            compressed.as_mut_ptr(),
            nbytes,
            0,
            wide_decoded.as_mut_ptr(),
            PIXELS as c_int,
            &mut width,
            &mut height,
            &mut scale,
            &mut status,
        );
    }
    assert_eq!(status, 0);
    assert_eq!((width, height, scale), (WIDTH, HEIGHT, 0));
    // The 64-bit implementation packs the decoded values back into 32-bit
    // integers after it uses the wider words for its intermediate work.
    let decoded =
        unsafe { std::slice::from_raw_parts(wide_decoded.as_ptr().cast::<c_int>(), PIXELS) };
    assert_eq!(decoded, input);
}
