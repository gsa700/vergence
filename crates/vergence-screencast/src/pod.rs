//! SPA pods, PipeWire's typed values (spa/pod/pod.h): an 8-byte header
//! (the body's size, its type), the body, padding to 8 bytes. Only what a
//! video stream's parameters need: ids, ints, a rectangle, fractions, a
//! choice, an object of properties.

// spa/utils/type.h
const ID: u32 = 3;
const INT: u32 = 4;
const RECTANGLE: u32 = 10;
const FRACTION: u32 = 11;
const OBJECT: u32 = 15;
const CHOICE: u32 = 19;

pub const OBJECT_FORMAT: u32 = 0x40003;
pub const OBJECT_PARAM_BUFFERS: u32 = 0x40004;
// spa/param/param.h
pub const PARAM_ENUM_FORMAT: u32 = 3;
pub const PARAM_FORMAT: u32 = 4;
pub const PARAM_BUFFERS: u32 = 5;
// spa/param/format.h
const FORMAT_MEDIA_TYPE: u32 = 1;
const FORMAT_MEDIA_SUBTYPE: u32 = 2;
const FORMAT_VIDEO_FORMAT: u32 = 0x20001;
const FORMAT_VIDEO_SIZE: u32 = 0x20003;
const FORMAT_VIDEO_FRAMERATE: u32 = 0x20004;
const FORMAT_VIDEO_MAX_FRAMERATE: u32 = 0x20005;
const MEDIA_TYPE_VIDEO: u32 = 2;
const MEDIA_SUBTYPE_RAW: u32 = 1;
/// spa/param/video/raw.h: blue, green, red, unused, a byte each (the
/// server's XRGB8888 in memory).
const VIDEO_FORMAT_BGRX: u32 = 8;
// spa/param/buffers.h
const BUFFERS_BUFFERS: u32 = 1;
const BUFFERS_BLOCKS: u32 = 2;
const BUFFERS_SIZE: u32 = 3;
const BUFFERS_STRIDE: u32 = 4;
const BUFFERS_DATA_TYPE: u32 = 6;
/// spa/buffer/buffer.h SPA_DATA_MemFd: shared memory another process maps.
const DATA_MEM_FD: u32 = 2;
// spa/pod/pod.h choice types
const CHOICE_RANGE: u32 = 1;
const CHOICE_FLAGS: u32 = 4;

fn pod(kind: u32, body: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(8 + body.len() + 7);
    out.extend_from_slice(&(body.len() as u32).to_ne_bytes());
    out.extend_from_slice(&kind.to_ne_bytes());
    out.extend_from_slice(body);
    while !out.len().is_multiple_of(8) {
        out.push(0);
    }
    out
}

fn id(v: u32) -> Vec<u8> {
    pod(ID, &v.to_ne_bytes())
}

fn int(v: i32) -> Vec<u8> {
    pod(INT, &v.to_ne_bytes())
}

fn pair(a: u32, b: u32) -> Vec<u8> {
    let mut v = a.to_ne_bytes().to_vec();
    v.extend_from_slice(&b.to_ne_bytes());
    v
}

/// A choice of `kind` over values of one type, each `size` bytes (the
/// default first, then as the kind says: a range's least and most).
fn choice(kind: u32, child: u32, size: u32, values: &[Vec<u8>]) -> Vec<u8> {
    let mut body = kind.to_ne_bytes().to_vec();
    body.extend_from_slice(&0u32.to_ne_bytes());
    body.extend_from_slice(&size.to_ne_bytes());
    body.extend_from_slice(&child.to_ne_bytes());
    for v in values {
        body.extend_from_slice(v);
    }
    pod(CHOICE, &body)
}

fn object(kind: u32, param: u32, props: &[(u32, Vec<u8>)]) -> Vec<u8> {
    let mut body = kind.to_ne_bytes().to_vec();
    body.extend_from_slice(&param.to_ne_bytes());
    for (key, value) in props {
        body.extend_from_slice(&key.to_ne_bytes());
        body.extend_from_slice(&0u32.to_ne_bytes());
        body.extend_from_slice(value);
    }
    pod(OBJECT, &body)
}

/// The one format offered: raw BGRx video of the screen's size, at a rate
/// that varies (pictures come when the screen changes), up to 60 a second.
pub fn video_format(width: u32, height: u32) -> Vec<u8> {
    object(
        OBJECT_FORMAT,
        PARAM_ENUM_FORMAT,
        &[
            (FORMAT_MEDIA_TYPE, id(MEDIA_TYPE_VIDEO)),
            (FORMAT_MEDIA_SUBTYPE, id(MEDIA_SUBTYPE_RAW)),
            (FORMAT_VIDEO_FORMAT, id(VIDEO_FORMAT_BGRX)),
            (FORMAT_VIDEO_SIZE, pod(RECTANGLE, &pair(width, height))),
            (FORMAT_VIDEO_FRAMERATE, pod(FRACTION, &pair(0, 1))),
            (FORMAT_VIDEO_MAX_FRAMERATE, choice(CHOICE_RANGE, FRACTION, 8, &[pair(60, 1), pair(1, 1), pair(60, 1)])),
        ],
    )
}

/// What a reader takes: raw BGRx video of any size and rate (the screen
/// sharing checks' reader).
pub fn any_video() -> Vec<u8> {
    object(
        OBJECT_FORMAT,
        PARAM_ENUM_FORMAT,
        &[
            (FORMAT_MEDIA_TYPE, id(MEDIA_TYPE_VIDEO)),
            (FORMAT_MEDIA_SUBTYPE, id(MEDIA_SUBTYPE_RAW)),
            (FORMAT_VIDEO_FORMAT, id(VIDEO_FORMAT_BGRX)),
            (FORMAT_VIDEO_SIZE, choice(CHOICE_RANGE, RECTANGLE, 8, &[pair(640, 480), pair(1, 1), pair(16384, 16384)])),
            (FORMAT_VIDEO_FRAMERATE, choice(CHOICE_RANGE, FRACTION, 8, &[pair(0, 1), pair(0, 1), pair(1000, 1)])),
        ],
    )
}

/// The buffers wanted once the format is agreed: shared memory a reader
/// maps, one picture each.
pub fn buffers(width: u32, height: u32) -> Vec<u8> {
    let stride = (width * 4) as i32;
    let i = |v: i32| v.to_ne_bytes().to_vec();
    object(
        OBJECT_PARAM_BUFFERS,
        PARAM_BUFFERS,
        &[
            (BUFFERS_BUFFERS, choice(CHOICE_RANGE, INT, 4, &[i(4), i(2), i(8)])),
            (BUFFERS_BLOCKS, int(1)),
            (BUFFERS_SIZE, int(stride * height as i32)),
            (BUFFERS_STRIDE, int(stride)),
            (BUFFERS_DATA_TYPE, choice(CHOICE_FLAGS, INT, 4, &[i(1 << DATA_MEM_FD)])),
        ],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn u(b: &[u8], at: usize) -> u32 {
        u32::from_ne_bytes(b[at..at + 4].try_into().unwrap())
    }

    #[test]
    fn pods_are_padded_and_sized() {
        let p = id(2);
        assert_eq!(p.len(), 16);
        assert_eq!((u(&p, 0), u(&p, 4), u(&p, 8)), (4, ID, 2));
        let r = pod(RECTANGLE, &pair(1920, 1080));
        assert_eq!((r.len(), u(&r, 0), u(&r, 8), u(&r, 12)), (16, 8, 1920, 1080));
    }

    #[test]
    fn the_format_is_an_object_of_six_properties() {
        let f = video_format(1280, 800);
        assert_eq!(u(&f, 4), OBJECT);
        assert_eq!(u(&f, 0) as usize + 8, f.len(), "its size covers the body");
        assert_eq!((u(&f, 8), u(&f, 12)), (OBJECT_FORMAT, PARAM_ENUM_FORMAT));
        // The first property: mediaType = video.
        assert_eq!((u(&f, 16), u(&f, 20)), (FORMAT_MEDIA_TYPE, 0));
        assert_eq!((u(&f, 24), u(&f, 28), u(&f, 32)), (4, ID, MEDIA_TYPE_VIDEO));
        // The size is found where its key says.
        let at = (16..f.len() - 4).step_by(8).find(|&i| u(&f, i) == FORMAT_VIDEO_SIZE).unwrap();
        assert_eq!((u(&f, at + 12), u(&f, at + 16), u(&f, at + 20)), (RECTANGLE, 1280, 800));
        // The choice's header: range, of fractions 8 bytes each, three values.
        let at = (16..f.len() - 4).step_by(8).find(|&i| u(&f, i) == FORMAT_VIDEO_MAX_FRAMERATE).unwrap();
        assert_eq!(u(&f, at + 8), 16 + 24);
        assert_eq!(
            (u(&f, at + 12), u(&f, at + 16), u(&f, at + 24), u(&f, at + 28)),
            (CHOICE, CHOICE_RANGE, 8, FRACTION)
        );
        assert_eq!((u(&f, at + 32), u(&f, at + 36)), (60, 1));
    }

    #[test]
    fn buffers_ask_for_shared_memory_of_a_picture() {
        let b = buffers(1280, 800);
        assert_eq!((u(&b, 8), u(&b, 12)), (OBJECT_PARAM_BUFFERS, PARAM_BUFFERS));
        let at = (16..b.len() - 4).step_by(8).find(|&i| u(&b, i) == BUFFERS_SIZE).unwrap();
        assert_eq!(u(&b, at + 16), 1280 * 800 * 4);
        assert_eq!(u(&b, 0) as usize + 8, b.len());
    }
}
