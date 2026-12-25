use super::*;
use sha2::{Digest, Sha256};
use tokio::io::AsyncReadExt;

#[tauri::command]
pub(super) async fn downloader_folders() -> Result<Vec<String>, String> {
    tauri::async_runtime::spawn_blocking(|| {
        let db=dirs::data_dir().ok_or("Pasta de dados indisponível")?.join("com.sfdownloader.app").join("sf_downloader.sqlite3");
        let conn=rusqlite::Connection::open_with_flags(db,rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(|_|"Histórico do SFDownloader indisponível. Escolha a pasta manualmente.")?;
        let mut query=conn.prepare("SELECT path FROM history_items WHERE action_type='download' AND status='completed' ORDER BY created_at DESC LIMIT 300").map_err(err)?;
        let mut folders=Vec::new();
        for row in query.query_map([],|r|r.get::<_,String>(0)).map_err(err)?{
            let path=std::path::PathBuf::from(row.map_err(err)?);
            if !path.is_absolute() || path.to_string_lossy().starts_with(r"\\") {continue}
            if let Some(parent)=path.parent(){
                let name=parent.to_string_lossy().to_string();
                if !folders.contains(&name) && path.is_file(){folders.push(name)}
                if folders.len()>=8 {break}
            }
        }
        Ok(folders)
    }).await.map_err(err)?
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn download_continues_from_interrupted_offset() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let task = tokio::spawn(async move {
            for (offset, length, part) in [(0, 6, "abc"), (3, 3, "def")] {
                let (mut stream, _) = listener.accept().await.unwrap();
                let mut request = Vec::new();
                while !request.ends_with(b"\r\n\r\n") {
                    request.push(stream.read_u8().await.unwrap());
                }
                assert!(String::from_utf8(request)
                    .unwrap()
                    .contains(&format!("offset={offset}")));
                stream.write_all(format!("HTTP/1.1 200 OK\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n{part}").as_bytes()).await.unwrap();
                stream.shutdown().await.unwrap();
            }
        });
        let dir = tempfile::tempdir().unwrap();
        let remote = Remote {
            identity: "test".into(),
            token: "test".into(),
            client: reqwest::Client::builder().no_proxy().build().unwrap(),
            base: format!("http://{addr}/").parse().unwrap(),
        };
        resumable(
            |_| {},
            &remote,
            "test",
            "download",
            "/example.txt",
            dir.path().to_str().unwrap(),
            None,
            Some(1),
            6,
        )
        .await
        .unwrap();
        task.await.unwrap();
        assert_eq!(
            std::fs::read(dir.path().join("example.txt")).unwrap(),
            b"abcdef"
        );
    }
}

#[tauri::command]
pub(super) fn to_tray(app: AppHandle) -> Result<(), String> {
    app.get_webview_window("main")
        .ok_or("Janela indisponível")?
        .hide()
        .map_err(err)
}

pub(super) fn tray(app: &tauri::App) -> tauri::Result<()> {
    use tauri::tray::{TrayIconBuilder, TrayIconEvent};
    let mut tray = TrayIconBuilder::new().tooltip("Abrir SFLink");
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    tray.on_tray_icon_event(|tray, event| {
        if let TrayIconEvent::Click { .. } = event {
            if let Some(w) = tray.app_handle().get_webview_window("main") {
                let _ = w.show();
                let _ = w.unminimize();
                let _ = w.set_focus();
            }
        }
    })
    .build(app)?;
    Ok(())
}

#[tauri::command]
pub(super) async fn exchange_text(
    state: State<'_, AppState>,
    text: Option<String>,
) -> Result<String, String> {
    let r = remote(&state)?;
    let req = match text {
        Some(value) if !value.is_empty() && value.len() <= 65536 => {
            r.request(reqwest::Method::POST, "v1/text")?.body(value)
        }
        Some(_) => return Err("Envie entre 1 e 65536 bytes".into()),
        None => r.request(reqwest::Method::GET, "v1/text")?,
    };
    let data = checked(
        req.timeout(Duration::from_secs(10))
            .send()
            .await
            .map_err(err)?,
    )
    .await?
    .json::<serde_json::Value>()
    .await
    .map_err(err)?;
    Ok(data["text"].as_str().unwrap_or_default().to_owned())
}

#[tauri::command]
pub(super) async fn same_file(
    state: State<'_, AppState>,
    local: String,
    path: String,
) -> Result<bool, String> {
    let r = remote(&state)?;
    let mut file = tokio::fs::File::open(local).await.map_err(err)?;
    let mut buf = vec![0; 131072];
    let mut hash = Sha256::new();
    loop {
        let n = file.read(&mut buf).await.map_err(err)?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
    }
    let response = r
        .request(reqwest::Method::GET, "v1/hash")?
        .query(&[("path", path)])
        .send()
        .await
        .map_err(err)?;
    let data = checked(response)
        .await?
        .json::<serde_json::Value>()
        .await
        .map_err(err)?;
    Ok(data["hash"] == format!("{:x}", hash.finalize()))
}

pub(super) async fn resumable<F: Fn(Progress) + Clone + Send + Sync + 'static>(
    emit: F,
    r: &Remote,
    id: &str,
    direction: &str,
    source: &str,
    destination: &str,
    name: Option<&str>,
    modified: Option<u64>,
    size: u64,
) -> Result<(), String> {
    if direction == "upload" {
        let mut file = tokio::fs::File::open(source).await.map_err(err)?;
        let meta = file.metadata().await.map_err(err)?;
        if !meta.is_file() || meta.len() != size {
            return Err("Arquivo alterado".into());
        }
        let filename = Path::new(source)
            .file_name()
            .and_then(|s| s.to_str())
            .ok_or("Nome inválido")?;
        valid_name(filename)?;
        let target = format!("{}/{}", destination.trim_end_matches('/'), filename);
        let mut offset = 0;
        while offset < size {
            let mut buf = vec![0; (size - offset).min(4194304) as usize];
            file.read_exact(&mut buf).await.map_err(err)?;
            if file.metadata().await.map_err(err)?.modified().ok() != meta.modified().ok() {
                return Err("Arquivo alterado".into());
            }
            for attempt in 0..=3 {
                let request = r
                    .request(reqwest::Method::PUT, "v1/chunk")?
                    .query(&[
                        ("path", target.as_str()),
                        ("id", id),
                        ("offset", &offset.to_string()),
                        ("total", &size.to_string()),
                    ])
                    .timeout(Duration::from_secs(45))
                    .body(buf.clone());
                match request.send().await {
                    Ok(resp) => {
                        checked(resp).await?;
                        break;
                    }
                    Err(_) if attempt < 3 => {
                        tokio::time::sleep(Duration::from_secs(1 << attempt)).await
                    }
                    Err(e) => return Err(err(e)),
                }
            }
            offset += buf.len() as u64;
            emit(Progress {
                id: id.into(),
                transferred: offset,
                total: size,
            });
        }
    } else if direction == "download" {
        let filename = name
            .or_else(|| source.rsplit('/').next())
            .ok_or("Nome inválido")?;
        valid_name(filename)?;
        let target = Path::new(destination).join(filename);
        if target.exists() {
            return Err("Arquivo já existente".into());
        }
        let temp = tempfile::NamedTempFile::new_in(destination).map_err(err)?;
        let mut file = tokio::fs::File::from_std(temp.as_file().try_clone().map_err(err)?);
        let mut offset = 0;
        let mut last = std::time::Instant::now();
        for attempt in 0..=3 {
            if attempt > 0 {
                tokio::time::sleep(Duration::from_secs(1 << (attempt - 1))).await
            }
            let mut req = r
                .request(reqwest::Method::GET, "v1/content")?
                .query(&[("path", source), ("offset", &offset.to_string())]);
            if let Some(stamp) = modified {
                req = req.query(&[("stamp", stamp)])
            }
            let Ok(response) = req.send().await else {
                continue;
            };
            let response = checked(response).await?;
            if response.content_length() != Some(size - offset) {
                return Err("Tamanho alterado".into());
            }
            let mut stream = response.bytes_stream();
            while let Ok(Some(Ok(buf))) =
                tokio::time::timeout(Duration::from_secs(30), stream.next()).await
            {
                file.write_all(&buf).await.map_err(err)?;
                offset += buf.len() as u64;
                if last.elapsed() >= Duration::from_millis(120) || offset == size {
                    emit(Progress {
                        id: id.into(),
                        transferred: offset,
                        total: size,
                    });
                    last = std::time::Instant::now();
                }
            }
            if offset == size {
                break;
            }
        }
        if offset != size {
            return Err("Download interrompido".into());
        }
        file.flush().await.map_err(err)?;
        file.sync_all().await.map_err(err)?;
        drop(file);
        temp.persist_noclobber(target).map_err(err)?;
    } else {
        return Err("Direção inválida".into());
    }
    Ok(())
}
