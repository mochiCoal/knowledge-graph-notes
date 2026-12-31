use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use std::sync::atomic::{AtomicBool, Ordering};

#[cfg(windows)]
fn recognize(
    bytes: &[u8],
    width: i32,
    height: i32,
    language: &str,
    cancel: &AtomicBool,
) -> Res<String> {
    use windows::{
        Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap},
        Media::Ocr::OcrEngine,
        Storage::Streams::DataWriter,
    };
    let unavailable = |_| "Windows OCR 不可用，请在系统语言选项中安装文字识别组件";
    let failed = |_| "无法识别这一页，请重试";
    let engine = if language.is_empty() {
        OcrEngine::TryCreateFromUserProfileLanguages()
    } else {
        let lang = windows::Globalization::Language::CreateLanguage(&language.into())
            .map_err(unavailable)?;
        OcrEngine::TryCreateFromLanguage(&lang)
    }
    .map_err(unavailable)?;
    let writer = DataWriter::new().map_err(failed)?;
    writer.WriteBytes(bytes).map_err(failed)?;
    let buffer = writer.DetachBuffer().map_err(failed)?;
    let image =
        SoftwareBitmap::CreateCopyFromBuffer(&buffer, BitmapPixelFormat::Gray8, width, height)
            .map_err(failed)?;
    let operation = engine.RecognizeAsync(&image).map_err(failed)?;
    let start = std::time::Instant::now();
    // WinRT AsyncStatus::Started = 0。只在后台线程等待，允许取消单页。
    while operation.Status().map_err(failed)?.0 == 0 {
        if cancel.load(Ordering::SeqCst) || start.elapsed().as_secs() >= 45 {
            let _ = operation.Cancel();
            return Err("识别已取消或超时，请重试".into());
        }
        std::thread::sleep(std::time::Duration::from_millis(40));
    }
    let lines = operation
        .GetResults()
        .map_err(failed)?
        .Lines()
        .map_err(failed)?;
    let mut text = Vec::new();
    for line in lines {
        text.push(line.Text().map_err(failed)?.to_string());
    }
    let mut result = text.join("\n");
    // Windows 中文识别器在相邻汉字间插入空格，合并后才能直接搜索词组。
    if engine
        .RecognizerLanguage()
        .and_then(|l| l.LanguageTag())
        .is_ok_and(|t| t.to_string().starts_with("zh"))
    {
        let han = |c: char| ('\u{3400}'..='\u{9fff}').contains(&c);
        let mut compact = String::new();
        let mut chars = result.chars().peekable();
        let mut prev = false;
        while let Some(ch) = chars.next() {
            if ch == ' ' && prev && chars.peek().is_some_and(|v| han(*v)) {
                continue;
            }
            compact.push(ch);
            prev = han(ch);
        }
        result = compact;
    }
    Ok(result)
}

#[cfg(not(windows))]
fn recognize(_: &[u8], _: i32, _: i32, _: &str, _: &AtomicBool) -> Res<String> {
    Err("此版本的本地 OCR 需要 Windows 文字识别组件".into())
}

fn check_pdf(c: &Connection, id: &str, page: i32) -> Res<String> {
    let (digest, kind) = active(c, id)?;
    if kind != "pdf" || !(1..=2_000_000).contains(&page) {
        return Err("请在 PDF 中选择有效页面".into());
    }
    Ok(digest)
}

fn save(
    c: &Connection,
    id: &str,
    page: i32,
    digest: &str,
    text: &str,
    cancel: &AtomicBool,
) -> Res<String> {
    let text = text.trim();
    if text.is_empty() {
        return Err("未识别出文字，请检查页面和系统识别语言后重试".into());
    }
    if text.len() > 512 * 1024 {
        return Err("单页识别文字过多".into());
    }
    let tx = Transaction::new_unchecked(c, TransactionBehavior::Immediate).map_err(err)?;
    if check_pdf(&tx, id, page)? != digest {
        return Err("原件已更换，请重新打开".into());
    }
    let size: i64 = tx.query_row(
        "SELECT COALESCE(sum(length(CAST(content AS BLOB))),0) FROM material_ocr_pages WHERE material_id=?1 AND page<>?2",
        params![id,page], |r| r.get(0)).map_err(err)?;
    if size + text.len() as i64 > 16 * 1024 * 1024 {
        return Err("识别文字超过单份资料 16 MB 上限".into());
    }
    tx.execute("INSERT INTO material_ocr_pages(material_id,page,content,updated_at) VALUES(?1,?2,?3,?4)
        ON CONFLICT(material_id,page) DO UPDATE SET content=excluded.content,updated_at=excluded.updated_at",
        params![id,page,text,now()]).map_err(err)?;
    if cancel.load(Ordering::SeqCst) {
        return Err("已取消识别".into());
    }
    tx.commit().map_err(err)?;
    outline::task::invalidate(Some(id));
    Ok(text.to_owned())
}

#[tauri::command]
pub fn get_material_ocr(app: AppHandle, id: String, page: i32) -> Res<Option<String>> {
    let c = db::get_connection(&app)?;
    check_pdf(&c, &id, page)?;
    c.query_row(
        "SELECT content FROM material_ocr_pages WHERE material_id=?1 AND page=?2",
        params![id, page],
        |r| r.get(0),
    )
    .optional()
    .map_err(err)
}

#[tauri::command]
pub async fn recognize_material_page(
    app: AppHandle,
    job_id: String,
    id: String,
    page: i32,
    width: i32,
    height: i32,
    pixels: String,
    language: String,
) -> Res<String> {
    jobs::run(job_id, move |cancel| {
        if !(1..=2400).contains(&width) || !(1..=2400).contains(&height) || pixels.len() > 7_680_000
        {
            return Err("识别图片尺寸超限".into());
        }
        let bytes = STANDARD.decode(pixels).map_err(|_| "图片数据无效")?;
        if bytes.len() != (width * height) as usize {
            return Err("图片尺寸不匹配".into());
        }
        let digest = check_pdf(&db::get_connection(&app)?, &id, page)?;
        let text = recognize(&bytes, width, height, &language, &cancel)?;
        save(
            &db::get_connection(&app)?,
            &id,
            page,
            &digest,
            &text,
            &cancel,
        )
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_retry_cancel_and_reindex_preserve_other_text() {
        let c = Connection::open_in_memory().unwrap();
        db::run_migrations(&c).unwrap();
        c.execute_batch(
            "INSERT INTO courses(id,name,created_at,updated_at) VALUES('c','数学','t','t');
        INSERT INTO materials(id,course_id,name,original,kind,size,digest,created_at,updated_at)
        VALUES('m','c','a','a','pdf',1,'original','t','t');",
        )
        .unwrap();
        let flag = AtomicBool::new(false);
        let write = |page, text| save(&c, "m", page, "original", text, &flag);
        write(1, "first").unwrap();
        write(2, "second").unwrap();
        write(2, "retry").unwrap();
        assert!(write(2, " ").is_err());
        flag.store(true, Ordering::SeqCst);
        assert!(write(1, "cancelled").is_err());
        reading::index_sections(
            &c,
            "m",
            vec![reading::SectionInput {
                locator: "page:1".into(),
                title: "".into(),
                content: "native".into(),
            }],
        )
        .unwrap();
        let read = || {
            c.query_row("SELECT group_concat(content, ',') FROM (SELECT content FROM material_search_sections ORDER BY ocr,seq)",[], |r| r.get::<_, Option<String>>(0)).unwrap()
        };
        assert_eq!(read().unwrap(), "native,first,retry");
        reading::clear_sections(&c, "m").unwrap();
        assert!(read().is_none());
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "需要本机 Windows OCR 语言组件"]
    fn windows_ocr_smoke() {
        // 合成“田日田”的灰度像素，不读取用户文件。
        let mut bytes = vec![255; 360 * 140];
        for i in 0..3 {
            let w = if i == 1 { 54 } else { 78 };
            for y in 0..82 {
                for x in 0..w {
                    if x < 5
                        || x >= w - 5
                        || y < 5
                        || y >= 77
                        || (39..44).contains(&y)
                        || (i != 1 && (37..42).contains(&x))
                    {
                        bytes[(30 + y) * 360 + 40 + i * 100 + x] = 0;
                    }
                }
            }
        }
        let text = recognize(&bytes, 360, 140, "zh-CN", &AtomicBool::new(false)).unwrap();
        assert_eq!(text, "田日田");
    }
}
