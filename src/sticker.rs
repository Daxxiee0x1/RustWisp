use image::{AnimationDecoder, ImageDecoder, RgbaImage, metadata::LoopCount};
use sha2::{Digest, Sha256};
use std::io::Cursor;

pub fn metadata(bytes: &[u8]) -> Option<(u32, u32, bool)> {
    if bytes.len() > 8 * 1024 * 1024 {
        return None;
    }
    let decoder = image::codecs::webp::WebPDecoder::new(Cursor::new(bytes)).ok()?;
    if decoder.total_bytes() > 16 * 1024 * 1024 {
        return None;
    }
    let (width, height) = decoder.dimensions();
    Some((width, height, decoder.has_animation()))
}

pub fn filehash(bytes: &[u8]) -> String {
    let digest: [u8; 32] = Sha256::digest(bytes).into();
    encode_hash(&digest)
}

pub fn encode_hash(digest: &[u8; 32]) -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut result = String::with_capacity(44);
    for chunk in digest.chunks(3) {
        let bits = u32::from_be_bytes([0, chunk[0], chunk[1], chunk.get(2).copied().unwrap_or(0)]);
        for offset in [18, 12, 6, 0] {
            result.push(if offset == 0 && chunk.len() == 2 {
                '='
            } else {
                ALPHABET[((bits >> offset) & 63) as usize] as char
            });
        }
    }
    result
}

pub fn original(path: &std::path::Path) -> Option<(String, Vec<u8>)> {
    use std::io::Read;
    let file = std::fs::File::open(path).ok()?;
    if !file.metadata().ok()?.is_file() { return None; }
    let mut bytes = Vec::new();
    file.take(8 * 1024 * 1024 + 1).read_to_end(&mut bytes).ok()?;
    metadata(&bytes)?;
    Some((filehash(&bytes), bytes))
}

pub fn normalize_hash(hash: &str) -> Option<String> {
    if hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()) {
        let mut digest = [0; 32];
        for (i, byte) in digest.iter_mut().enumerate() {
            *byte = u8::from_str_radix(&hash[2*i..2*i+2], 16).ok()?;
        }
        return Some(encode_hash(&digest));
    }
    let raw = hash.strip_suffix('=').unwrap_or(hash);
    (raw.len() == 43 && raw.bytes().all(|b| b.is_ascii_alphanumeric() || b"+/-_".contains(&b)))
        .then(|| format!("{}=", raw.replace('-', "+").replace('_', "/")))
}

pub struct Animation {
    pub frames: Vec<RgbaImage>,
    pub clock: Clock,
}

pub struct Clock {
    ends: Vec<u64>,
    loops: Option<u32>,
    elapsed: u64,
}

impl Clock {
    pub fn advance(&mut self, delta: u64) {
        self.elapsed = self.elapsed.saturating_add(delta);
    }

    pub fn frame(&self) -> (usize, Option<u64>) {
        let duration = self.ends.last().copied().unwrap_or(1);
        if self
            .loops
            .is_some_and(|n| self.elapsed / duration >= u64::from(n))
        {
            return (self.ends.len().saturating_sub(1), None);
        }
        let cursor = self.elapsed % duration;
        let ix = self.ends.partition_point(|t| *t <= cursor);
        (ix, Some(self.ends[ix] - cursor))
    }
}

fn thumbnail(image: RgbaImage, edge: u32) -> RgbaImage {
    if image.width().max(image.height()) <= edge {
        return image;
    }
    image::DynamicImage::ImageRgba8(image)
        .thumbnail(edge, edge)
        .into_rgba8()
}

pub fn decode(bytes: &[u8]) -> Option<Animation> {
    if bytes.len() > 8 * 1024 * 1024 {
        return None;
    }
    let (frames, loops) = match image::guess_format(bytes).ok()? {
        image::ImageFormat::Gif => {
            let dec = image::codecs::gif::GifDecoder::new(Cursor::new(bytes)).ok()?;
            if dec.total_bytes() > 16 * 1024 * 1024 {
                return None;
            }
            let loops = dec.loop_count();
            (dec.into_frames(), loops)
        }
        image::ImageFormat::WebP => {
            let dec = image::codecs::webp::WebPDecoder::new(Cursor::new(bytes)).ok()?;
            if !dec.has_animation() || dec.total_bytes() > 16 * 1024 * 1024 {
                return None;
            }
            let loops = dec.loop_count();
            (dec.into_frames(), loops)
        }
        _ => return None,
    };
    let mut output = Vec::new();
    let mut ends = Vec::new();
    let mut elapsed = 0u64;
    let mut edge = 224;
    let mut used = 0;
    for frame in frames {
        let frame = frame.ok()?;
        let (num, den) = frame.delay().numer_denom_ms();
        elapsed += u64::from((num / den.max(1)).max(1));
        ends.push(elapsed);
        let mut image = thumbnail(frame.into_buffer(), edge);
        // Resize composited previews, never the decoder canvas or the original file.
        while used + image.len() > 3 * 1024 * 1024 {
            if edge <= 1 {
                return None;
            }
            edge /= 2;
            image = thumbnail(image, edge);
            output = output.into_iter().map(|old| thumbnail(old, edge)).collect();
            used = output.iter().map(|im| im.len()).sum::<usize>();
        }
        used += image.len();
        output.push(image);
    }
    let loops = match loops {
        LoopCount::Infinite => None,
        LoopCount::Finite(n) => Some(n.get()),
    };
    (output.len() > 1).then_some(Animation {
        frames: output,
        clock: Clock {
            ends,
            loops,
            elapsed: 0,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn still(r: u8) -> Vec<u8> {
        let mut data = Vec::new();
        image::codecs::webp::WebPEncoder::new_lossless(&mut data)
            .encode(&[r, 0, 0, 128], 1, 1, image::ExtendedColorType::Rgba8)
            .unwrap();
        data
    }
    fn chunk(data: &mut Vec<u8>, tag: &[u8], content: &[u8]) {
        data.extend(tag);
        data.extend((content.len() as u32).to_le_bytes());
        data.extend(content);
        if !content.len().is_multiple_of(2) {
            data.push(0);
        }
    }
    #[test]
    fn animated_webp_keeps_alpha_timing_and_last_frame() {
        assert_eq!(metadata(&still(0)), Some((1, 1, false)));
        assert!(decode(&still(0)).is_none());
        let mut data = b"RIFF\0\0\0\0WEBP".to_vec();
        chunk(&mut data, b"VP8X", &[18, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        chunk(&mut data, b"ANIM", &[0, 0, 0, 0, 0, 0]);
        for i in 0..70u8 {
            let mut header = vec![0; 16];
            header[12] = if i == 0 { 20 } else { 40 };
            header[15] = 2;
            header.extend(&still(i)[12..]);
            chunk(&mut data, b"ANMF", &header);
        }
        let length = data.len() as u32 - 8;
        data[4..8].copy_from_slice(&length.to_le_bytes());
        assert_eq!(metadata(&data), Some((1, 1, true)));
        let mut animation = decode(&data).unwrap();
        assert_eq!(animation.frames.len(), 70);
        assert_eq!(animation.frames[69].as_raw(), &[69, 0, 0, 128]);
        assert_eq!(animation.clock.frame(), (0, Some(20)));
        animation.clock.advance(20);
        assert_eq!(animation.clock.frame(), (1, Some(40)));
        animation.clock.advance(69 * 40);
        assert_eq!(animation.clock.frame(), (0, Some(20)));
    }
    #[test]
    fn finite_animation_stops_on_last_frame_and_bad_data_is_rejected() {
        let mut clock = Clock {
            ends: vec![35, 120, 225],
            loops: Some(2),
            elapsed: 0,
        };
        clock.advance(225);
        assert_eq!(clock.frame(), (0, Some(35)));
        clock.advance(225);
        assert_eq!(clock.frame(), (2, None));
        assert!(decode(b"invalid").is_none());
        assert!(metadata(b"RIFF").is_none());
    }

    #[test]
    fn favorite_identity_uses_standard_sha256_base64() {
        assert_eq!(normalize_hash(&"00".repeat(32)), Some(encode_hash(&[0; 32])));
        assert_eq!(normalize_hash("sticker-42.webp"), None);
        assert_eq!(
            filehash(b"abc"),
            "ungWv48Bz+pBQUDeXa4iI7ADYaOWF3qctBD/YfIAFa0="
        );
    }
}
