//! WebP encoding for uploads, keeping the colour profile.
//!
//! Swift decodes and resizes the photo with ImageIO in its own colour space
//! (Display P3 for iPhone photos) and passes RGBA pixels plus the ICC profile.
//! We encode lossy WebP with libwebp and add the profile as an ICCP chunk
//! (WebPMux), so viewers render the colours as shot.

use libwebp_sys as w;

#[derive(Debug, thiserror::Error)]
pub enum WebpError {
    #[error("bad image size")]
    Size,
    #[error("WebP encoding failed")]
    Encode,
    #[error("WebP container failed")]
    Mux,
}

/// Encode RGBA (8-bit, row stride = width*4, straight alpha) to lossy WebP.
/// `quality` 0..100. `icc`: ICC profile bytes to embed (empty = none).
pub fn encode_rgba(rgba: &[u8], width: u32, height: u32, quality: f32, icc: &[u8]) -> Result<Vec<u8>, WebpError> {
    if width == 0 || height == 0 || width > 16383 || height > 16383 || rgba.len() < (width * height * 4) as usize {
        return Err(WebpError::Size);
    }
    // 1) bitstream
    let mut out: *mut u8 = std::ptr::null_mut();
    let len = unsafe { w::WebPEncodeRGBA(rgba.as_ptr(), width as i32, height as i32, (width * 4) as i32, quality.clamp(0.0, 100.0), &mut out) };
    if len == 0 || out.is_null() {
        return Err(WebpError::Encode);
    }
    let bitstream = unsafe { std::slice::from_raw_parts(out, len) }.to_vec();
    unsafe { w::WebPFree(out as *mut _) };
    if icc.is_empty() {
        return Ok(bitstream);
    }
    // 2) container with ICCP chunk
    unsafe {
        let mux = w::WebPMuxNew();
        if mux.is_null() {
            return Err(WebpError::Mux);
        }
        let img = w::WebPData { bytes: bitstream.as_ptr(), size: bitstream.len() };
        let prof = w::WebPData { bytes: icc.as_ptr(), size: icc.len() };
        let ok = w::WebPMuxSetImage(mux, &img, 1) == w::WebPMuxError::WEBP_MUX_OK
            && w::WebPMuxSetChunk(mux, c"ICCP".as_ptr(), &prof, 1) == w::WebPMuxError::WEBP_MUX_OK;
        let mut assembled = w::WebPData { bytes: std::ptr::null(), size: 0 };
        let ok = ok && w::WebPMuxAssemble(mux, &mut assembled) == w::WebPMuxError::WEBP_MUX_OK;
        w::WebPMuxDelete(mux);
        if !ok || assembled.bytes.is_null() {
            return Err(WebpError::Mux);
        }
        let v = std::slice::from_raw_parts(assembled.bytes, assembled.size).to_vec();
        w::WebPFree(assembled.bytes as *mut _);
        Ok(v)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_with_and_without_icc() {
        let (w_, h) = (64u32, 48u32);
        let mut px = vec![0u8; (w_ * h * 4) as usize];
        for (i, p) in px.chunks_mut(4).enumerate() {
            p.copy_from_slice(&[(i % 256) as u8, 120, 200, 255]);
        }
        let plain = encode_rgba(&px, w_, h, 80.0, &[]).unwrap();
        assert_eq!(&plain[0..4], b"RIFF");
        assert_eq!(&plain[8..12], b"WEBP");
        let icc = vec![7u8; 548]; // stand-in profile bytes
        let with = encode_rgba(&px, w_, h, 80.0, &icc).unwrap();
        // extended format with an ICCP chunk carrying our bytes
        assert_eq!(&with[12..16], b"VP8X");
        let pos = with.windows(4).position(|c| c == b"ICCP").expect("ICCP chunk");
        let size = u32::from_le_bytes(with[pos + 4..pos + 8].try_into().unwrap()) as usize;
        assert_eq!(size, icc.len());
        assert_eq!(&with[pos + 8..pos + 8 + size], &icc[..]);
        assert!(encode_rgba(&px, 0, 1, 80.0, &[]).is_err());
    }
}

// ---------- animated WebP (drawing timeline posts) ----------

/// Builds an animated WebP one frame at a time (Swift renders each frame and
/// hands it over, so only one bitmap is alive at once).
#[derive(uniffi::Object)]
pub struct AnimWebp {
    inner: std::sync::Mutex<AnimInner>,
}

struct AnimInner {
    enc: *mut w::WebPAnimEncoder,
    width: u32,
    height: u32,
    quality: f32,
    last_ms: i32,
    frames: u32,
}

// the encoder pointer is only touched under the mutex
unsafe impl Send for AnimInner {}

impl Drop for AnimInner {
    fn drop(&mut self) {
        if !self.enc.is_null() {
            unsafe { w::WebPAnimEncoderDelete(self.enc) };
            self.enc = std::ptr::null_mut();
        }
    }
}

fn config(quality: f32) -> Option<w::WebPConfig> {
    let mut c = std::mem::MaybeUninit::<w::WebPConfig>::uninit();
    let ok = unsafe { w::WebPConfigInitInternal(c.as_mut_ptr(), w::WebPPreset::WEBP_PRESET_DRAWING, quality.clamp(0.0, 100.0), w::WEBP_ENCODER_ABI_VERSION as i32) };
    if ok == 0 {
        return None;
    }
    let mut c = unsafe { c.assume_init() };
    c.method = 4;
    Some(c)
}

#[uniffi::export]
impl AnimWebp {
    /// `quality` 0..100 (lossy). Loops forever.
    #[uniffi::constructor]
    pub fn new(width: u32, height: u32, quality: f32) -> Result<std::sync::Arc<Self>, crate::engine::NosnyaError> {
        if width == 0 || height == 0 || width > 2048 || height > 2048 {
            return Err(crate::engine::NosnyaError::Msg("bad size".into()));
        }
        let mut o = std::mem::MaybeUninit::<w::WebPAnimEncoderOptions>::uninit();
        if unsafe { w::WebPAnimEncoderOptionsInitInternal(o.as_mut_ptr(), w::WEBP_MUX_ABI_VERSION as i32) } == 0 {
            return Err(crate::engine::NosnyaError::Msg("WebP init failed".into()));
        }
        let mut o = unsafe { o.assume_init() };
        o.anim_params.loop_count = 0;
        o.anim_params.bgcolor = 0xffff_ffff;
        // keyframes now and then so viewers can seek; mixed lossy/lossless per frame
        o.kmin = 9;
        o.kmax = 17;
        o.allow_mixed = 1;
        let enc = unsafe { w::WebPAnimEncoderNewInternal(width as i32, height as i32, &o, w::WEBP_MUX_ABI_VERSION as i32) };
        if enc.is_null() {
            return Err(crate::engine::NosnyaError::Msg("WebP encoder failed".into()));
        }
        Ok(std::sync::Arc::new(AnimWebp { inner: std::sync::Mutex::new(AnimInner { enc, width, height, quality, last_ms: -1, frames: 0 }) }))
    }

    /// Add a frame shown from `timestamp_ms` (increasing). RGBA, straight alpha.
    pub fn add_frame(&self, rgba: Vec<u8>, timestamp_ms: i32) -> Result<(), crate::engine::NosnyaError> {
        let mut g = self.inner.lock().unwrap();
        if g.enc.is_null() {
            return Err(crate::engine::NosnyaError::Msg("already finished".into()));
        }
        if rgba.len() < (g.width * g.height * 4) as usize || timestamp_ms <= g.last_ms {
            return Err(crate::engine::NosnyaError::Msg("bad frame".into()));
        }
        let c = config(g.quality).ok_or_else(|| crate::engine::NosnyaError::Msg("WebP config failed".into()))?;
        let mut pic = std::mem::MaybeUninit::<w::WebPPicture>::uninit();
        if unsafe { w::WebPPictureInitInternal(pic.as_mut_ptr(), w::WEBP_ENCODER_ABI_VERSION as i32) } == 0 {
            return Err(crate::engine::NosnyaError::Msg("WebP picture failed".into()));
        }
        let mut pic = unsafe { pic.assume_init() };
        pic.width = g.width as i32;
        pic.height = g.height as i32;
        pic.use_argb = 1;
        let ok = unsafe { w::WebPPictureImportRGBA(&mut pic, rgba.as_ptr(), (g.width * 4) as i32) } != 0
            && unsafe { w::WebPAnimEncoderAdd(g.enc, &mut pic, timestamp_ms, &c) } != 0;
        unsafe { w::WebPPictureFree(&mut pic) };
        if !ok {
            return Err(crate::engine::NosnyaError::Msg("WebP frame failed".into()));
        }
        g.last_ms = timestamp_ms;
        g.frames += 1;
        Ok(())
    }

    /// Finish; `end_ms` is when the last frame stops showing. Returns the file.
    pub fn finish(&self, end_ms: i32) -> Result<Vec<u8>, crate::engine::NosnyaError> {
        let mut g = self.inner.lock().unwrap();
        if g.enc.is_null() || g.frames == 0 || end_ms <= g.last_ms {
            return Err(crate::engine::NosnyaError::Msg("no frames".into()));
        }
        let ok = unsafe { w::WebPAnimEncoderAdd(g.enc, std::ptr::null_mut(), end_ms, std::ptr::null()) } != 0;
        let mut data = w::WebPData::default();
        let ok = ok && unsafe { w::WebPAnimEncoderAssemble(g.enc, &mut data) } != 0;
        let out = if ok && !data.bytes.is_null() { unsafe { std::slice::from_raw_parts(data.bytes, data.size) }.to_vec() } else { vec![] };
        unsafe { w::WebPDataClear(&mut data) };
        unsafe { w::WebPAnimEncoderDelete(g.enc) };
        g.enc = std::ptr::null_mut();
        if out.is_empty() {
            return Err(crate::engine::NosnyaError::Msg("WebP assemble failed".into()));
        }
        Ok(out)
    }
}

#[cfg(test)]
mod anim_tests {
    use super::*;

    #[test]
    fn animated_webp_has_frames() {
        let (w_, h_) = (64u32, 48u32);
        let a = AnimWebp::new(w_, h_, 80.0).unwrap();
        for f in 0..5 {
            let mut px = vec![255u8; (w_ * h_ * 4) as usize];
            for y in 0..h_ {
                for x in 0..(f * 12).min(w_) {
                    let i = ((y * w_ + x) * 4) as usize;
                    px[i] = 200;
                    px[i + 1] = 30;
                    px[i + 2] = 60;
                }
            }
            a.add_frame(px, f as i32 * 100).unwrap();
        }
        let out = a.finish(2500).unwrap();
        assert_eq!(&out[..4], b"RIFF");
        assert_eq!(&out[8..12], b"WEBP");
        assert!(out.windows(4).any(|w| w == b"ANIM"));
        assert!(out.windows(4).filter(|w| *w == b"ANMF").count() >= 2);
        // finished: no more frames
        assert!(a.add_frame(vec![0; (w_ * h_ * 4) as usize], 3000).is_err());
        std::fs::write(std::env::temp_dir().join("nosnya-anim-test.webp"), &out).unwrap();
    }
}
