mod fixture;
use aoi_assets::{archive, decode};

#[test]
fn bmp_palette_padding_and_orientation() {
    for bits in [1, 4, 8, 24] {
        let b = fixture::bitmap(bits);
        let img = decode(&b).unwrap();
        assert_eq!(img.pixels, [31, 31744, 31, 31744, 31, 31744]);
        assert!(decode(&b[..b.len() - 1]).is_err());
    }
}
#[test]
fn vfs_bounds() {
    let mut b = [0u8; 50];
    b[..4].copy_from_slice(b"VF\x01\x01");
    b[4] = 1;
    b[6] = 32;
    b[8] = 32;
    b[12] = 50;
    b[16..21].copy_from_slice(b"a.iph");
    b[35] = 48;
    b[39] = 2;
    b[43] = 2;
    assert_eq!(archive(&b).unwrap(), [("a.iph".to_string(), &b[48..])]);
    b[16..22].copy_from_slice(&[0x82, 0xa8, 0x82, 0xdc, 0x82, 0xaf]);
    b[35] = 50;
    b[39] = 0;
    b[43] = 0;
    assert_eq!(archive(&b).unwrap(), [("おまけ".to_owned(), &b[50..])]);
    b[39] = 2;
    b[43] = 2;
    b[35] = 49;
    assert!(archive(&b).is_err());
    b[35] = 48;
    b[43] = 3;
    assert!(archive(&b).is_err());
}
#[test]
fn iph_to_png() {
    let mut b = fixture::iph();
    let img = decode(&b).unwrap();
    assert_eq!(img.pixels, [0x801f, 0xfc00, 0x7c00]);
    assert_eq!(img.origin, [169, 0]);
    assert_eq!(img.tile, [3, 1]);
    let mut out = Vec::new();
    img.write_png(&mut out).unwrap();
    let mut reader = png::Decoder::new(out.as_slice()).read_info().unwrap();
    let mut rgba = [0; 12];
    reader.next_frame(&mut rgba).unwrap();
    assert_eq!(rgba, [0, 0, 255, 0, 255, 0, 0, 128, 255, 0, 0, 255]);
    b[92] = 2;
    assert!(decode(&b).is_err());
}

#[test]
fn raw_ipg() {
    let mut b = [0; 90];
    b[..4].copy_from_slice(b"RIFF");
    b[8..16].copy_from_slice(b"IPG\0fmt ");
    b[16] = 36;
    b[20] = 3;
    b[22] = 3;
    b[56..60].copy_from_slice(b"bmp ");
    b[60] = 34;
    b[64] = 1;
    b[66] = 1;
    b[80] = 16;
    b[88..].copy_from_slice(&0x83e0u16.to_le_bytes());
    assert_eq!(decode(&b).unwrap().pixels, [0x83e0]);
}
