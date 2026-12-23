//! Pages of a PDF as pictures and the text in a picture, both through Windows itself.

#[cfg(windows)]
mod through_windows {
    use image::RgbImage;
    use std::path::Path;
    use windows::core::{Result, HSTRING};
    use windows::Data::Pdf::{PdfDocument, PdfPageRenderOptions};
    use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
    use windows::Media::Ocr::OcrEngine;
    use windows::Storage::StorageFile;
    use windows::Storage::Streams::{DataReader, DataWriter, InMemoryRandomAccessStream};
    use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};

    /// These calls wait for one another; in a thread with windows of its own that could never end.
    fn apart<T: Send + 'static>(work: impl FnOnce() -> Result<T> + Send + 'static) -> std::result::Result<T, String> {
        std::thread::spawn(move || {
            let begun = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
            let done = work();
            if begun {
                unsafe { CoUninitialize() };
            }
            done
        })
        .join()
        .map_err(|_| "it failed inside Kovan".to_string())?
        .map_err(|e| format!("Windows could not do it: {} ({})", e.message(), e.code()))
    }

    pub fn picture(path: &Path, page: usize) -> std::result::Result<RgbImage, String> {
        let path = HSTRING::from(path.to_string_lossy().replace('/', "\\"));
        let png = apart(move || {
            let file = StorageFile::GetFileFromPathAsync(&path)?.get()?;
            let page = PdfDocument::LoadFromFileAsync(&file)?.get()?.GetPage(page.saturating_sub(1) as u32)?;
            let size = page.Size()?;
            let how = PdfPageRenderOptions::new()?;
            how.SetDestinationWidth((size.Width * 2.2).clamp(200.0, 3000.0) as u32)?;
            let stream = InMemoryRandomAccessStream::new()?;
            page.RenderWithOptionsToStreamAsync(&stream, &how)?.get()?;
            let mut bytes = vec![0u8; stream.Size()? as usize];
            let reader = DataReader::CreateDataReader(&stream.GetInputStreamAt(0)?)?;
            reader.LoadAsync(bytes.len() as u32)?.get()?;
            reader.ReadBytes(&mut bytes)?;
            Ok(bytes)
        })?;
        image::load_from_memory(&png).map(|p| p.into_rgb8()).map_err(|e| e.to_string())
    }

    pub fn recognise(picture: &RgbImage) -> std::result::Result<Vec<String>, String> {
        let picture = picture.clone();
        apart(move || {
            let most = OcrEngine::MaxImageDimension()?;
            let scale = (most as f32 / picture.width().max(picture.height()) as f32).min(1.0);
            let (w, h) = ((picture.width() as f32 * scale) as u32, (picture.height() as f32 * scale) as u32);
            let picture =
                if scale < 1.0 { image::imageops::resize(&picture, w, h, image::imageops::FilterType::Triangle) } else { picture };
            let bgra: Vec<u8> = picture.pixels().flat_map(|p| [p[2], p[1], p[0], 255]).collect();
            let writer = DataWriter::new()?;
            writer.WriteBytes(&bgra)?;
            let bitmap = SoftwareBitmap::CreateCopyFromBuffer(
                &writer.DetachBuffer()?,
                BitmapPixelFormat::Bgra8,
                picture.width() as i32,
                picture.height() as i32,
            )?;
            let found = OcrEngine::TryCreateFromUserProfileLanguages()?.RecognizeAsync(&bitmap)?.get()?;
            let mut words = vec![];
            for line in found.Lines()? {
                for word in line.Words()? {
                    let place = word.BoundingRect()?;
                    words.push(([place.X, place.Y, place.Height], word.Text()?.to_string()));
                }
            }
            Ok(super::rows(words))
        })
    }
}

#[cfg(windows)]
pub use through_windows::{picture, recognise};

#[cfg(not(windows))]
pub fn picture(_path: &std::path::Path, _page: usize) -> Result<image::RgbImage, String> {
    Err("only on Windows".into())
}

#[cfg(not(windows))]
pub fn recognise(_picture: &image::RgbImage) -> Result<Vec<String>, String> {
    Err("only on Windows".into())
}

/// Words with their place (left, top, height) as lines: Windows gives the columns of a table one after
/// the other, but a label and its value stand beside each other.
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
fn rows(mut words: Vec<([f32; 3], String)>) -> Vec<String> {
    words.sort_by(|a, b| (a.0[1] + a.0[2] / 2.0).total_cmp(&(b.0[1] + b.0[2] / 2.0)));
    let mut rows: Vec<Vec<([f32; 3], String)>> = vec![];
    for word in words {
        let middle = word.0[1] + word.0[2] / 2.0;
        match rows.last_mut() {
            Some(row) if row.last().is_some_and(|(r, _)| (middle - r[1] - r[2] / 2.0).abs() < r[2].max(word.0[2]) * 0.5) => row.push(word),
            _ => rows.push(vec![word]),
        }
    }
    rows.into_iter()
        .map(|mut row| {
            row.sort_by(|a, b| a.0[0].total_cmp(&b.0[0]));
            row.into_iter().map(|(_, text)| text).collect::<Vec<_>>().join(" ")
        })
        .collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_label_and_its_value_come_in_one_line() {
        let word = |x: f32, y: f32, text: &str| ([x, y, 20.0], text.to_string());
        let words = vec![word(0.0, 0.0, "Total"), word(0.0, 40.0, "Due"), word(300.0, 3.0, "84,20"), word(300.0, 42.0, "28.12.2026")];
        assert_eq!(super::rows(words), ["Total 84,20", "Due 28.12.2026"]);
    }
}
