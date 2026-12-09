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
