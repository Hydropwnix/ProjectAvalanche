use std::ffi::c_void;
use std::ptr::NonNull;

use ssx_content::movie::{Limits, av1};

use crate::av1::{Expect, Frame, Settings};
use crate::yuv::packed_len;

unsafe extern "C" {
    fn ssx_vt_open(width: i32, height: i32) -> *mut c_void;
    fn ssx_vt_decode(decoder: *mut c_void, unit: *const u8, len: usize, pts: i64, dst: *mut u8, capacity: usize)
    -> i32;
    fn ssx_vt_close(decoder: *mut c_void);
}

pub(super) struct Hardware {
    session: NonNull<c_void>,
    expect: Expect,
    started: bool,
}

impl Hardware {
    pub fn open(settings: &Settings, expect: Expect) -> Result<Option<Self>, String> {
        let limits = Limits::default();
        let (w, h) = (expect.width, expect.height);
        if !(limits.min_side..=limits.max_width).contains(&w)
            || !(limits.min_side..=limits.max_height).contains(&h)
            || w * h > settings.max_pixels
        {
            return Err(format!("unsupported movie dimensions {w} × {h}"));
        }
        if expect.mono || w % 2 != 0 || h % 2 != 0 {
            return Ok(None);
        }
        // SAFETY: dimensions are checked above. A non-null session is uniquely owned.
        let session = unsafe { ssx_vt_open(w as i32, h as i32) };
        Ok(NonNull::new(session).map(|session| Self { session, expect, started: false }))
    }

    // PORT(choice): use rav1d for full-range mod clips to preserve their levels. VideoToolbox here outputs
    // video-range NV12. Only the first unit can be retried without losing reference pictures.
    fn supports(&self, unit: &[u8]) -> Result<bool, String> {
        let limits = Limits::default();
        let obus = av1::obus(unit, limits.max_obus)?;
        let Some(header) = obus.iter().find(|o| o.kind == av1::OBU_SEQUENCE_HEADER) else {
            return Ok(false);
        };
        let seq = av1::SequenceHeader::parse(&unit[header.payload.0..header.payload.1], &limits)?;
        Ok((seq.max_width, seq.max_height) == (self.expect.width, self.expect.height)
            && !seq.color.full_range
            && !seq.mono)
    }

    pub fn decode(&mut self, unit: &[u8], pts_ns: i64) -> Result<Option<Frame>, String> {
        if !self.started && !self.supports(unit)? {
            return Ok(None);
        }
        let (width, height) = (self.expect.width, self.expect.height);
        let mut planes = vec![0; packed_len(width as usize, height as usize, false)];
        // SAFETY: the bridge copies the input, checks the output size and completes
        // the callback synchronously. Neither slice is retained across this call.
        let code = unsafe {
            ssx_vt_decode(self.session.as_ptr(), unit.as_ptr(), unit.len(), pts_ns, planes.as_mut_ptr(), planes.len())
        };
        if code != 0 {
            if !self.started {
                return Ok(None);
            }
            return Err(format!("VideoToolbox AV1 decode failed at {pts_ns} ns (OSStatus {code})"));
        }
        if !self.started {
            ssx_core::eprintln!("AV1: VideoToolbox hardware decoding");
        }
        self.started = true;
        Ok(Some(Frame { pts_ns, width, height, rgba: Vec::new(), planes: Some(planes) }))
    }
}

impl Drop for Hardware {
    fn drop(&mut self) {
        // SAFETY: this is the one owner and no decode call is in progress.
        unsafe { ssx_vt_close(self.session.as_ptr()) };
    }
}
