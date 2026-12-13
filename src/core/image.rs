//! 画像ファイルの書き出し（24bit BMP・PNG・画像 1 枚だけの最小 PDF）

/// RGB の画像（上の行から、1 画素 3 バイト）
#[derive(Debug, Clone)]
pub struct RgbImage {
    pub width: usize,
    pub height: usize,
    pub rgb: Vec<u8>,
}

/// 24bit BMP（下の行から・BGR 順・各行 4 バイト境界）のバイト列
pub fn encode_bmp(img: &RgbImage) -> Vec<u8> {
    let row = (img.width * 3).div_ceil(4) * 4;
    let image_size = row * img.height;
    let file_size = 14 + 40 + image_size;
    let mut out = Vec::with_capacity(file_size);
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&(file_size as u32).to_le_bytes());
    out.extend_from_slice(&[0, 0, 0, 0]);
    out.extend_from_slice(&54u32.to_le_bytes());
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(img.width as i32).to_le_bytes());
    out.extend_from_slice(&(img.height as i32).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&24u16.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes()); // BI_RGB
    out.extend_from_slice(&(image_size as u32).to_le_bytes());
    out.extend_from_slice(&0i32.to_le_bytes());
    out.extend_from_slice(&0i32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&dib_pixels(img));
    out
}

/// 24bit PNG のバイト列。大きすぎる画像などで作れないときは None
pub fn encode_png(img: &RgbImage) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let w = u32::try_from(img.width).ok()?;
    let h = u32::try_from(img.height).ok()?;
    let mut enc = png::Encoder::new(&mut out, w, h);
    enc.set_color(png::ColorType::Rgb);
    enc.set_depth(png::BitDepth::Eight);
    let mut writer = enc.write_header().ok()?;
    writer.write_image_data(&img.rgb).ok()?;
    writer.finish().ok()?;
    Some(out)
}

/// BMP の画素部分（BITMAPINFOHEADER の後ろに続く）
fn dib_pixels(img: &RgbImage) -> Vec<u8> {
    let row = (img.width * 3).div_ceil(4) * 4;
    let mut out = vec![0u8; row * img.height];
    for y in 0..img.height {
        let src = &img.rgb[(img.height - 1 - y) * img.width * 3..][..img.width * 3];
        let dst = &mut out[y * row..][..img.width * 3];
        for x in 0..img.width {
            dst[x * 3] = src[x * 3 + 2];
            dst[x * 3 + 1] = src[x * 3 + 1];
            dst[x * 3 + 2] = src[x * 3];
        }
    }
    out
}

/// 画像 1 枚を 1 ページに貼った PDF 1.4（ページの大きさ＝画素数をポイントとして扱う）
pub fn encode_pdf(img: &RgbImage) -> Vec<u8> {
    let (w, h) = (img.width, img.height);
    let mut out: Vec<u8> = Vec::new();
    let mut offsets = Vec::new();
    out.extend_from_slice(b"%PDF-1.4\n");
    let content = format!("q {w} 0 0 {h} 0 0 cm /Im0 Do Q");
    let mut obj = |out: &mut Vec<u8>, body: &[u8]| {
        offsets.push(out.len());
        out.extend_from_slice(body);
    };
    obj(
        &mut out,
        b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n",
    );
    obj(
        &mut out,
        b"2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n",
    );
    obj(
        &mut out,
        format!(
            "3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {w} {h}] \
             /Resources << /XObject << /Im0 5 0 R >> >> /Contents 4 0 R >>\nendobj\n"
        )
        .as_bytes(),
    );
    obj(
        &mut out,
        format!(
            "4 0 obj\n<< /Length {} >>\nstream\n{content}\nendstream\nendobj\n",
            content.len()
        )
        .as_bytes(),
    );
    let mut img_obj = format!(
        "5 0 obj\n<< /Type /XObject /Subtype /Image /Width {w} /Height {h} \
         /ColorSpace /DeviceRGB /BitsPerComponent 8 /Length {} >>\nstream\n",
        img.rgb.len()
    )
    .into_bytes();
    img_obj.extend_from_slice(&img.rgb);
    img_obj.extend_from_slice(b"\nendstream\nendobj\n");
    obj(&mut out, &img_obj);
    let xref = out.len();
    out.extend_from_slice(b"xref\n0 6\n0000000000 65535 f \n");
    for o in &offsets {
        out.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!("trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes(),
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bmp_and_pdf_headers() {
        let img = RgbImage {
            width: 3,
            height: 2,
            rgb: vec![255, 0, 0, 0, 255, 0, 0, 0, 255, 1, 2, 3, 4, 5, 6, 7, 8, 9],
        };
        let bmp = encode_bmp(&img);
        assert_eq!(&bmp[..2], b"BM");
        // 1 行 9 バイト → 12 バイトに揃う
        assert_eq!(bmp.len(), 54 + 12 * 2);
        // 下の行が先頭、BGR 順
        assert_eq!(&bmp[54..57], &[3, 2, 1]);
        assert_eq!(&bmp[66..69], &[0, 0, 255]);
        let png = encode_png(&img).unwrap();
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        let mut reader = png::Decoder::new(std::io::Cursor::new(png))
            .read_info()
            .unwrap();
        let mut back = vec![0; reader.output_buffer_size().unwrap()];
        reader.next_frame(&mut back).unwrap();
        assert_eq!(back, img.rgb);
        let pdf = encode_pdf(&img);
        assert!(pdf.starts_with(b"%PDF-1.4\n"));
        assert!(pdf.ends_with(b"%%EOF\n"));
    }
}
