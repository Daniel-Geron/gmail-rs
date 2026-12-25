//! Pages of a PDF attachment as pictures for the preview, drawn by Windows' own PDF renderer
//! (Windows.Data.Pdf), so nothing extra is needed.

use crate::mail::Ev;
use std::sync::Arc;
use std::sync::mpsc::{Sender, channel};
use windows::Data::Pdf::{PdfDocument, PdfPageRenderOptions};
use windows::Storage::Streams::{DataReader, DataWriter, InMemoryRandomAccessStream};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::core::{GUID, HSTRING};

/// Why a PDF isn't shown.
#[derive(Clone, Debug, PartialEq)]
pub enum Trouble {
    /// it wants a password, or another one than it got
    Locked,
    Broken(String),
}

fn trouble(e: windows::core::Error) -> Trouble {
    // ERROR_WRONG_PASSWORD
    if e.code().0 as u32 == 0x8007_052b {
        return Trouble::Locked;
    }
    let m = e.message();
    Trouble::Broken(if m.is_empty() { format!("This PDF can't be shown ({:#x}).", e.code().0) } else { format!("This PDF can't be shown: {m}") })
}

/// A PDF somebody is looking at. A thread of its own has it open and draws the pages that are
/// asked for; it ends when this is let go.
pub struct Doc {
    ask: Sender<(usize, u32)>,
    /// how big its pages are, in points
    pub pages: Vec<(f32, f32)>,
}

impl Doc {
    /// Page `i`, this many pixels wide: it comes as [`Ev::PdfPage`].
    pub fn draw(&self, i: usize, width: u32) {
        let _ = self.ask.send((i, width));
    }
}

/// Opens a PDF for the viewer. `tell` gets [`Ev::PdfOpened`] and then its pages.
pub fn open(bytes: Arc<Vec<u8>>, password: String, key: String, tell: impl Fn(Ev) + Send + 'static) {
    std::thread::spawn(move || {
        com();
        let begin = || -> windows::core::Result<(PdfDocument, Vec<(f32, f32)>)> {
            let doc = load(&bytes, &password)?;
            let size = |i| doc.GetPage(i)?.Size().map(|s| (s.Width.max(1.0), s.Height.max(1.0)));
            let pages = (0..doc.PageCount()?).map(size).collect::<Result<_, _>>()?;
            Ok((doc, pages))
        };
        let (doc, pages) = match begin() {
            Ok(x) => x,
            Err(e) => return tell(Ev::PdfOpened { key, res: Err(trouble(e)) }),
        };
        let (ask, asks) = channel();
        tell(Ev::PdfOpened { key: key.clone(), res: Ok(Doc { ask, pages }) });
        for (page, width) in asks {
            // (as a bitmap: packing and unpacking it would take longer than drawing it)
            let img = picture(&doc, page as u32, width, true).ok().and_then(|b| crate::images::decode(&b, 16_000));
            tell(Ev::PdfPage { key: key.clone(), page, width, img });
        }
    });
}

/// PNG pictures of the first `max` pages, `width` pixels wide, and how many pages there are.
/// Blocks: call it from a background thread.
pub fn pages(bytes: &[u8], password: &str, width: u32, max: u32) -> Result<(Vec<Vec<u8>>, u32), Trouble> {
    com();
    let all = || -> windows::core::Result<(Vec<Vec<u8>>, u32)> {
        let doc = load(bytes, password)?;
        let n = doc.PageCount()?;
        Ok(((0..n.min(max)).map(|i| picture(&doc, i, width, false)).collect::<Result<_, _>>()?, n))
    };
    all().map_err(trouble)
}

fn com() {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
}

fn load(bytes: &[u8], password: &str) -> windows::core::Result<PdfDocument> {
    let input = InMemoryRandomAccessStream::new()?;
    let w = DataWriter::CreateDataWriter(&input)?;
    w.WriteBytes(bytes)?;
    w.StoreAsync()?.join()?;
    w.FlushAsync()?.join()?;
    w.DetachStream()?;
    input.Seek(0)?;
    if password.is_empty() {
        PdfDocument::LoadFromStreamAsync(&input)?.join()
    } else {
        PdfDocument::LoadFromStreamWithPasswordAsync(&input, &HSTRING::from(password))?.join()
    }
}

fn picture(doc: &PdfDocument, i: u32, width: u32, bitmap: bool) -> windows::core::Result<Vec<u8>> {
    let page = doc.GetPage(i)?;
    let s = InMemoryRandomAccessStream::new()?;
    let o = PdfPageRenderOptions::new()?;
    o.SetDestinationWidth(width)?;
    if bitmap {
        // (Windows.Graphics.Imaging.BitmapEncoder.BmpEncoderId)
        o.SetBitmapEncoderId(GUID::from_u128(0x69be8bb4_d66d_47c8_865a_ed1589433782))?;
    }
    page.RenderWithOptionsToStreamAsync(&s, &o)?.join()?;
    let size = s.Size()? as u32;
    let r = DataReader::CreateDataReader(&s.GetInputStreamAt(0)?)?;
    r.LoadAsync(size)?.join()?;
    let mut buf = vec![0u8; size as usize];
    r.ReadBytes(&mut buf)?;
    Ok(buf)
}

/// A small valid PDF of these pages of text (the first line of each is its heading), for the
/// demo mode and the tests. Plain ASCII only (the standard Helvetica font).
pub fn sample(pages: &[&[&str]]) -> Vec<u8> {
    let esc = |s: &str| s.replace('\\', "\\\\").replace('(', "\\(").replace(')', "\\)");
    let n = pages.len();
    // 1: catalog, 2: page list, 3: font, then each page and its text
    let kids: Vec<String> = (0..n).map(|i| format!("{} 0 R", 4 + i * 2)).collect();
    let mut objs = vec!["<</Type/Catalog/Pages 2 0 R>>".to_string(), format!("<</Type/Pages/Kids[{}]/Count {n}>>", kids.join(" ")), "<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>".to_string()];
    for (i, lines) in pages.iter().enumerate() {
        objs.push(format!("<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Resources<</Font<</F1 3 0 R>>>>/Contents {} 0 R>>", 5 + i * 2));
        let mut s = String::from("0.92 0.26 0.21 rg 0 772 612 20 re f 0 0 0 rg\nBT\n72 700 Td\n");
        for (k, l) in lines.iter().enumerate() {
            let (size, gap) = match k {
                0 => (24, 0),
                1 => (13, 40),
                _ => (13, 21),
            };
            s += &format!("/F1 {size} Tf\n0 -{gap} Td\n({}) Tj\n", esc(l));
        }
        s += "ET";
        objs.push(format!("<</Length {}>>\nstream\n{s}\nendstream", s.len()));
    }
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut at = vec![];
    for (i, o) in objs.iter().enumerate() {
        at.push(out.len());
        out.extend(format!("{} 0 obj\n{o}\nendobj\n", i + 1).bytes());
    }
    let xref = out.len();
    out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).bytes());
    for a in at {
        out.extend(format!("{a:010} 00000 n \n").bytes());
    }
    out.extend(format!("trailer\n<</Size {}/Root 1 0 R>>\nstartxref\n{xref}\n%%EOF\n", objs.len() + 1).bytes());
    out
}

/// A PDF that wants the password "123456789": one page of 200 by 100 points, red below and white
/// above.
#[cfg(test)]
pub fn locked() -> Vec<u8> {
    use base64::Engine;
    const FILE: &str = "JVBERi0xLjMKJeLjz9MKMSAwIG9iago8PAovUHJvZHVjZXIgPDFlZTg0ZmQzYmM+Cj4+CmVuZG9iagoyIDAgb2JqCjw8Ci9UeXBlIC9QYWdlcwovQ291bnQgMQovS2lkcyBbIDQgMCBSIF0KPj4KZW5kb2JqCjMg\
         MCBvYmoKPDwKL1R5cGUgL0NhdGFsb2cKL1BhZ2VzIDIgMCBSCj4+CmVuZG9iago0IDAgb2JqCjw8Ci9UeXBlIC9QYWdlCi9SZXNvdXJjZXMgPDwKPj4KL01lZGlhQm94IFsgMC4wIDAuMCAyMDAgMTAwIF0KL1Bh\
         cmVudCAyIDAgUgovQ29udGVudHMgNSAwIFIKPj4KZW5kb2JqCjUgMCBvYmoKPDwKL0xlbmd0aCAyNAo+PgpzdHJlYW0KwMtw6GEZAlLslcfTGgAszKJxAnhwdrKECmVuZHN0cmVhbQplbmRvYmoKNiAwIG9iago8\
         PAovViAyCi9SIDMKL0xlbmd0aCAxMjgKL1AgNDI5NDk2NzI5MgovRmlsdGVyIC9TdGFuZGFyZAovTyA8MGQzNjg1OGUxODg5NWM5NThjYzVjNTY1M2NlNmNhNWI2YjYzZGFjNGNkMDYwMmI2NWY4NzNjOWM2MTU3\
         ODhlNT4KL1UgPDFmZWUyYWJlMjI2NTA0MGFkZTk0NDdkNzk1NmYwMmY3MjhiZjRlNWU0ZTc1OGE0MTY0MDA0ZTU2ZmZmYTAxMDg+Cj4+CmVuZG9iagp4cmVmCjAgNwowMDAwMDAwMDAwIDY1NTM1IGYgCjAwMDAw\
         MDAwMTUgMDAwMDAgbiAKMDAwMDAwMDA1OSAwMDAwMCBuIAowMDAwMDAwMTE4IDAwMDAwIG4gCjAwMDAwMDAxNjcgMDAwMDAgbiAKMDAwMDAwMDI3NyAwMDAwMCBuIAowMDAwMDAwMzUxIDAwMDAwIG4gCnRyYWls\
         ZXIKPDwKL1NpemUgNwovUm9vdCAzIDAgUgovSW5mbyAxIDAgUgovSUQgWyA8NjIzNzYyNjEzOTM1MzUzMTM5MzkzNTY1NjQzNjM0MzA2NDM0MzY2MzYxNjQ2MTMzMzIzMjY2MzAzMjMxMzAzOT4gPDYyMzc2MjYx\
         MzkzNTM1MzEzOTM5MzU2NTY0MzYzNDMwNjQzNDM2NjM2MTY0NjEzMzMyMzI2NjMwMzIzMTMwMzk+IF0KL0VuY3J5cHQgNiAwIFIKPj4Kc3RhcnR4cmVmCjU2NgolJUVPRgo=";
    base64::engine::general_purpose::STANDARD.decode(FILE).unwrap()
}

#[cfg(test)]
mod tests {
    /// Windows draws the pages as PNGs.
    #[test]
    fn renders_pages() {
        let sample = super::sample(&[&["One", "first page"], &["Two"]]);
        let (pages, n) = super::pages(&sample, "", 400, 1).expect("rendered");
        assert_eq!(n, 2, "page count");
        assert_eq!(pages.len(), 1, "only as many as asked for");
        assert!(pages[0].starts_with(b"\x89PNG"), "a PNG");
    }

    #[test]
    fn passwords() {
        use super::Trouble::*;
        let file = super::locked();
        assert_eq!(super::pages(&file, "", 400, 9).unwrap_err(), Locked);
        assert_eq!(super::pages(&file, "12345", 400, 9).unwrap_err(), Locked);
        assert_eq!(super::pages(&file, "123456789", 400, 9).unwrap().1, 1);
        assert!(matches!(super::pages(b"no pdf", "", 400, 9), Err(Broken(_))));
    }

    /// The viewer's way: opened once, and then page by page in the size that's needed.
    #[test]
    fn page_by_page() {
        use crate::mail::Ev;
        use std::time::Duration;
        let (tx, rx) = std::sync::mpsc::channel();
        super::open(std::sync::Arc::new(super::locked()), "123456789".into(), "k".into(), move |ev| drop(tx.send(ev)));
        let Ok(Ev::PdfOpened { key, res: Ok(doc) }) = rx.recv_timeout(Duration::from_secs(20)) else { panic!("it doesn't open") };
        assert_eq!((key.as_str(), doc.pages.len()), ("k", 1));
        assert!((doc.pages[0].0 / doc.pages[0].1 - 2.0).abs() < 0.001, "{:?}", doc.pages);
        for w in [300, 900] {
            doc.draw(0, w);
            let Ok(Ev::PdfPage { page: 0, width, img: Some(img), .. }) = rx.recv_timeout(Duration::from_secs(20)) else { panic!("no page") };
            assert_eq!((width, img.size()), (w, [w as usize, w as usize / 2]));
            let at = |x: usize, y: usize| img.pixels()[y * img.size()[0] + x].to_array();
            assert_eq!((at(20, 20), at(20, w as usize / 2 - 20)), ([255; 4], [255, 0, 0, 255]));
        }
        doc.draw(7, 100);
        assert!(matches!(rx.recv_timeout(Duration::from_secs(20)), Ok(Ev::PdfPage { page: 7, img: None, .. })), "there's no such page");
        // the thread ends with it
        drop(doc);
        assert!(rx.recv_timeout(Duration::from_secs(20)).is_err());
    }
}
