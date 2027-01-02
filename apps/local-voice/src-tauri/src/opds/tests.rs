use super::*;
use crate::library::{AudioVersion, LibraryBook, TextVersion};
use crate::projekte::tests_p4c::{buch, env, projekt, Env};
use std::collections::BTreeSet;
use std::fs;
use tokio::io::AsyncReadExt;
use wai_projekte::Klasse;

const PDF: &[u8] = include_bytes!("../../tests/fixtures/buchimport/kapitel-schriftgroesse.pdf");

async fn fixture() -> (Env, Share, String) {
    let e = env().await;
    let shared = projekt(&e, Klasse::Internal).await;
    let hidden = projekt(&e, Klasse::Internal).await;
    let data = e.ordner.join("data");
    for (n, title) in [(1, "A & <B>"), (2, "Privat"), (3, "Zwei"), (4, "Nur Ton")] {
        let id = format!("book_{n}");
        let page_id = format!("page_{n}");
        buch(&e, &id, None, "synthetic");
        e.dienst
            .buch_zuordnen(if n == 2 { &hidden } else { &shared }, &id)
            .await
            .unwrap();
        let dir = data.join("library").join(&id);
        let page = dir.join("fassungen").join(&page_id);
        fs::create_dir_all(&page).unwrap();
        let book = LibraryBook {
            id,
            title: title.into(),
            authors: vec!["März".into()],
            added_ms: n as f64 * 1000.,
            text: (n != 4).then_some(TextVersion {
                page_id,
                origin: "document".into(),
                source_name: Some("quelle.pdf".into()),
            }),
            audio: (n == 4).then_some(AudioVersion {
                file: "nicht-teilen.mp3".into(),
                ..Default::default()
            }),
            ..Default::default()
        };
        crate::library::sync_write_book(&dir, &book).unwrap();
        fs::write(
            page.join("state.json"),
            r#"{"text":"Testabsatz","summary":"Intern"}"#,
        )
        .unwrap();
        if n == 1 {
            let source = e.ordner.join("quelle.pdf");
            fs::write(&source, PDF).unwrap();
            let (_, digest) = crate::library::pdf::prepare(&source).unwrap();
            let bytes = crate::library::pdf::verified(&source, &digest.unwrap()).unwrap();
            crate::library::pdf::store(&page, &bytes).unwrap();
            fs::write(page.join("quelle.pdf"), b"%PDF-1.4\nprivate").unwrap();
            let docs = page.join("ki/dokumente");
            fs::create_dir_all(&docs).unwrap();
            let id = "01ARZ3NDEKTSV4RRFFQ69G5FAV";
            fs::write(docs.join("index.json"), serde_json::json!({"documents":[{
                "id":id,"title":"Kurzfassung","template_id":"builtin:kurzbuch","template_title":"Kurzbuch",
                "source":{"kind":"book"},"source_label":"","created_ms":1,"modified_ms":1,"words":1,"model":"test"
            }]}).to_string()).unwrap();
            fs::write(docs.join(format!("{id}.md")), "Kurztext").unwrap();
        }
    }
    let share = Share {
        data,
        projects: e.dienst.clone(),
        ids: vec![shared],
        profile: None,
        jobs: Arc::new(Semaphore::new(1)),
        pause: None,
    };
    (e, share, hidden)
}

fn xml(bytes: &[u8]) -> &str {
    let mut reader = quick_xml::Reader::from_reader(bytes);
    let mut depth = 0;
    let mut roots = 0;
    loop {
        use quick_xml::events::Event;
        match reader.read_event().unwrap() {
            Event::Start(_) => {
                if depth == 0 {
                    roots += 1;
                }
                depth += 1;
            }
            Event::End(_) => depth -= 1,
            Event::Eof => break,
            _ => {}
        }
    }
    assert_eq!((roots, depth), (1, 0));
    std::str::from_utf8(bytes).unwrap()
}

#[test]
fn only_private_ipv4_and_nearby_peers() {
    for ip in [
        "0.0.0.0",
        "127.0.0.1",
        "::",
        "::1",
        "169.254.1.1",
        "8.8.8.8",
        "localhost",
        "192.168.1.1:42",
    ] {
        assert!(lan_address(ip).is_err());
    }
    let ip = lan_address("192.168.1.10").unwrap();
    let networks = [
        sysinfo::IpNetwork {
            addr: "10.0.0.1".parse().unwrap(),
            prefix: 8,
        },
        sysinfo::IpNetwork {
            addr: ip.into(),
            prefix: 23,
        },
        sysinfo::IpNetwork {
            addr: ip.into(),
            prefix: 25,
        },
    ];
    assert_eq!(unique_prefix(ip, networks[..1].iter()), None);
    assert_eq!(unique_prefix(ip, networks[..2].iter()), Some(23));
    assert_eq!(unique_prefix(ip, networks.iter()), None);
    // Auswahl: nur private IPv4 mit eindeutigem Präfix, sortiert, ohne Doppel.
    assert_eq!(
        private_addresses(networks[..2].iter()),
        vec!["10.0.0.1", "192.168.1.10"]
    );
    assert_eq!(private_addresses(networks.iter()), vec!["10.0.0.1"]);
    let public = [sysinfo::IpNetwork {
        addr: "8.8.8.8".parse().unwrap(),
        prefix: 24,
    }];
    assert!(private_addresses(public.iter()).is_empty());
    assert!(nearby(ip, 24, "192.168.1.11".parse().unwrap()));
    assert!(!nearby(ip, 23, "192.168.2.11".parse().unwrap()));
    assert!(nearby(ip, 23, "192.168.0.11".parse().unwrap()));
    assert!(!nearby(ip, 25, "192.168.1.135".parse().unwrap()));
    assert!(nearby(ip, 25, "192.168.1.126".parse().unwrap()));
    assert!(!nearby(ip, 1, "193.0.0.1".parse().unwrap()));
    for prefix in [0, 33, 255] {
        assert!(!nearby(ip, prefix, "192.168.1.11".parse().unwrap()));
    }
}

#[tokio::test]
async fn display_name_never_authorizes_a_private_attachment() {
    let (e, share, _) = fixture().await;
    let page = share.data.join("library/book_3/fassungen/page_3");
    fs::write(page.join("quelle.pdf"), b"%PDF-1.4\nprivate").unwrap();
    assert!(share
        .response("http://test/", "book_3/page_3.pdf")
        .await
        .is_none());
    let (_, bytes) = share.response("http://test/", "all").await.unwrap();
    assert!(!xml(&bytes).contains("book_3/page_3.pdf"));
    let source = e.ordner.join("quelle.pdf");
    let (_, digest) = crate::library::pdf::prepare(&source).unwrap();
    fs::write(&source, b"%PDF-1.4\nchanged").unwrap();
    assert!(crate::library::pdf::verified(&source, &digest.unwrap()).is_err());
    let page = share.data.join("library/book_1/fassungen/page_1");
    assert!(crate::library::pdf::store(&page, b"%PDF-1.4\nchanged").is_err());
    let (_, bytes) = share
        .response("http://test/", "book_1/page_1.pdf")
        .await
        .unwrap();
    assert!(bytes == PDF);
    fs::write(page.join("original/source.pdf"), b"%PDF-1.4\nchanged").unwrap();
    assert!(share
        .response("http://test/", "book_1/page_1.pdf")
        .await
        .is_none());
}

#[tokio::test]
async fn removal_during_epub_preparation_cancels_the_connection() {
    let (e, mut share, _) = fixture().await;
    let pause = Arc::new(tokio::sync::Notify::new());
    share.pause = Some(pause.clone());
    let mut state = Opds::default();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let status = state.start(listener, share.clone()).await.unwrap();
    let url = url::Url::parse(status.url.as_deref().unwrap()).unwrap();
    let mut client = TcpStream::connect(addr).await.unwrap();
    client
        .write_all(
            format!(
                "GET {}book_1/page_1.epub HTTP/1.1\r\nHost: {addr}\r\nAuthorization: Basic {}\r\n\r\n",
                url.path(),
                auth(&status)
            )
            .as_bytes(),
        )
        .await
        .unwrap();
    tokio::time::timeout(Duration::from_secs(5), pause.notified())
        .await
        .unwrap();
    assert!(e
        .dienst
        .buch_entfernen(&share.ids[0], "book_1")
        .await
        .unwrap());
    let mut bytes = vec![];
    let _ = tokio::time::timeout(Duration::from_secs(5), client.read_to_end(&mut bytes))
        .await
        .unwrap();
    assert!(bytes.is_empty());
    assert_eq!(state.status().await.requests, 0);
    assert!(get(
        addr,
        &auth(&status),
        &format!("{}book_1/page_1.epub", url.path())
    )
    .await
    .0
    .starts_with("HTTP/1.1 404 "));
    state.disable().await;
}

#[tokio::test]
async fn deleting_last_project_closes_listener_even_with_pending_client() {
    let (e, share, _) = fixture().await;
    let mut state = Opds::default();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    state.start(listener, share.clone()).await.unwrap();
    let _idle = TcpStream::connect(addr).await.unwrap();
    e.dienst.loeschen(&share.ids[0]).await.unwrap();
    tokio::time::timeout(Duration::from_secs(3), async {
        while !state.0.as_ref().unwrap().task.is_finished() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    assert!(!state.status().await.enabled);
    assert!(TcpStream::connect(addr).await.is_err());
}

#[tokio::test]
async fn deleting_one_selection_keeps_only_the_surviving_project() {
    let (e, mut share, hidden) = fixture().await;
    share.ids.push(hidden.clone());
    let mut state = Opds::default();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let status = state.start(listener, share.clone()).await.unwrap();
    let url = url::Url::parse(status.url.as_deref().unwrap()).unwrap();
    e.dienst.loeschen(&share.ids[0]).await.unwrap();
    assert_eq!(state.status().await.collection_ids, vec![hidden]);
    let (_, bytes) = get(addr, &auth(&status), &format!("{}all", url.path())).await;
    assert!(xml(&bytes).contains("Privat"));
    assert!(!xml(&bytes).contains("book_1"));
    state.disable().await;
}

fn single_atom_entry(bytes: &[u8]) -> String {
    let mut reader = quick_xml::Reader::from_reader(bytes);
    let mut depth = 0;
    let mut entry = None;
    loop {
        use quick_xml::events::Event;
        match reader.read_event().unwrap() {
            Event::Start(tag) if depth == 1 && tag.name().as_ref() == b"entry" => {
                assert!(entry.is_none());
                entry = Some(reader.read_text(tag.name()).unwrap().into_owned());
            }
            Event::Start(_) => depth += 1,
            Event::End(_) => depth -= 1,
            Event::Eof => break,
            _ => {}
        }
    }
    entry.expect("KOReader benötigt einen Eintrag direkt unter <feed>")
}

#[tokio::test]
async fn audiobooks_are_navigable_atom_entries() {
    let (_e, share, _) = fixture().await;
    let base = "http://test/";
    let (_, root) = share.response(base, "").await.unwrap();
    assert!(xml(&root).contains("href=\"http://test/audiobooks\""));
    let (kind, bytes) = share.response(base, "audiobooks").await.unwrap();
    assert!(kind.contains("kind=navigation"));
    let entry = single_atom_entry(&bytes);
    assert!(entry.contains("<title>Nur Ton</title>"));
    assert!(entry.contains("<name>März</name>"));
    assert!(entry.contains("rel=\"subsection\""));
    assert!(!entry.contains("opds-spec.org/acquisition") && !entry.contains(".mp3"));
    let route = "book_4/ed_book_4/metadata";
    assert!(entry.contains(&format!("href=\"{base}{route}\"")));
    let (kind, detail) = share.response(base, route).await.unwrap();
    assert!(kind.contains("kind=acquisition"));
    assert!(entry.contains(&format!("type=\"{kind}\"")));
    assert!(xml(&detail).contains("<title>Nur Ton – März</title>"));
    let item = single_atom_entry(&detail);
    assert!(item.contains("<title>Nur Ton</title>"));
    assert!(item.contains("<author><name>März</name></author>"));
    assert!(item.contains("<summary>Hörbuch – nur Metadaten</summary>"));
    assert_eq!(item.matches("<link ").count(), 1);
    assert!(item.contains("rel=\"http://opds-spec.org/acquisition\""));
    assert!(item.contains("type=\"text/plain\""));
    let text = "book_4/ed_book_4.txt";
    assert!(item.contains(&format!("href=\"{base}{text}\"")));
    assert!(!xml(&detail).contains(".mp3") && !xml(&detail).contains("audio/"));
    let (kind, metadata) = share.response(base, text).await.unwrap();
    assert!(kind.starts_with("text/plain"));
    assert!(metadata == "Hörbuch\nNur Ton\nMärz".as_bytes());
    assert!(share.response(base, "book_4/ed_book_4.mp3").await.is_none());
    assert!(share
        .response(base, "book_2/ed_book_2/metadata")
        .await
        .is_none());
}

fn auth(status: &OpdsStatus) -> String {
    STANDARD.encode(format!(
        "{}:{}",
        status.user.as_deref().unwrap(),
        status.password.as_deref().unwrap()
    ))
}

async fn get(addr: SocketAddr, auth: &str, path: &str) -> (String, Vec<u8>) {
    get_raw(
        addr,
        &format!("GET {path} HTTP/1.1\r\nHost: {addr}\r\nAuthorization: Basic {auth}\r\n\r\n"),
    )
    .await
}

async fn get_raw(addr: SocketAddr, request: &str) -> (String, Vec<u8>) {
    let mut s = TcpStream::connect(addr).await.unwrap();
    s.write_all(request.as_bytes()).await.unwrap();
    let mut bytes = vec![];
    s.read_to_end(&mut bytes).await.unwrap();
    let i = bytes.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4;
    (
        String::from_utf8(bytes[..i].to_vec()).unwrap(),
        bytes[i..].to_vec(),
    )
}

#[tokio::test]
async fn unauthorized_has_no_body_and_disable_closes_even_with_pending_client() {
    let mut state = Opds::default();
    assert!(!state.status().await.enabled);
    let (_e, share, _) = fixture().await;
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let status = state.start(listener, share).await.unwrap();
    let url = url::Url::parse(status.url.as_deref().unwrap()).unwrap();
    let password = status.password.clone().unwrap();
    // Das Geheimnis steht nicht in der Adresse.
    assert_eq!(url.path(), "/opds/");
    assert!(!status.url.as_deref().unwrap().contains(&password));
    assert_eq!(password.len(), 24);
    let wrong = STANDARD.encode(format!("lesen:{}x", password));
    for request in [
        format!("GET /opds/ HTTP/1.1\r\nHost: {addr}\r\n\r\n"),
        format!("GET /opds/all HTTP/1.1\r\nAuthorization: Basic {wrong}\r\n\r\n"),
        format!("GET /opds/book_1/page_1.epub HTTP/1.1\r\nAuthorization: Bearer {}\r\n\r\n", auth(&status)),
        // Doppelte Felder sind mehrdeutig und werden abgewiesen.
        format!(
            "GET /opds/ HTTP/1.1\r\nAuthorization: Basic {wrong}\r\nAuthorization: Basic {}\r\n\r\n",
            auth(&status)
        ),
    ] {
        let (head, body) = get_raw(addr, &request).await;
        assert!(head.starts_with("HTTP/1.1 401 "), "{head}");
        assert!(head.contains("WWW-Authenticate: Basic realm=\"Local Voice AI\""));
        assert!(body.is_empty());
    }
    let (head, _) = get(addr, &auth(&status), "/anderes/all").await;
    assert!(head.starts_with("HTTP/1.1 404 "));
    // Kleinschreibung des Feldnamens ist erlaubt.
    let (head, body) = get_raw(
        addr,
        &format!(
            "GET /opds/ HTTP/1.1\r\nauthorization: basic {}\r\n\r\n",
            auth(&status)
        ),
    )
    .await;
    assert!(head.starts_with("HTTP/1.1 200 "));
    let feed = xml(&body);
    assert!(feed.contains("kind=navigation"));
    assert!(feed.contains(&format!("href=\"http://{addr}/opds/all\"")));
    assert!(!feed.contains(&password));
    let (head, _) = get(addr, &auth(&status), "/opds").await;
    assert!(head.starts_with("HTTP/1.1 200 "));
    let status = state.status().await;
    assert_eq!(status.requests, 2);
    assert_eq!(status.recent_ms.len(), 2);
    // Die Sitzung und der Server halten beide diese Zugangsdaten. Ein neuer
    // Dienst auf demselben Port hat eine eigene Instanz.
    let credential = Arc::downgrade(&state.0.as_ref().unwrap().credential);
    let mut idle = TcpStream::connect(addr).await.unwrap();
    tokio::time::timeout(Duration::from_secs(10), state.disable())
        .await
        .unwrap();
    assert!(!state.status().await.enabled);
    assert!(credential.upgrade().is_none());
    let mut byte = [0];
    match tokio::time::timeout(Duration::from_secs(10), idle.read(&mut byte))
        .await
        .unwrap()
    {
        Ok(0) => {}
        Err(e) if e.kind() == std::io::ErrorKind::ConnectionReset => {}
        result => panic!("Wartende Verbindung nicht geschlossen: {result:?}"),
    }
}

#[test]
fn limiter_caps_requests_failures_and_bytes_per_minute() {
    let mut limit = Limiter::new();
    let start = limit.start;
    for _ in 0..MAX_REQUESTS {
        assert!(limit.admit(start));
    }
    assert!(!limit.admit(start));
    assert!(limit.admit(start + WINDOW));
    limit.failures = MAX_FAILURES;
    assert!(!limit.admit(start + WINDOW));
    let later = start + WINDOW * 2;
    assert!(limit.admit(later));
    limit.bytes = MAX_BYTES;
    assert!(!limit.admit(later));
}

#[tokio::test]
async fn brute_force_is_throttled_with_retry_after() {
    let (_e, share, _) = fixture().await;
    let mut state = Opds::default();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let status = state.start(listener, share).await.unwrap();
    for _ in 0..MAX_FAILURES {
        let (head, _) = get(addr, "bGVzZW46eA==", "/opds/").await;
        assert!(head.starts_with("HTTP/1.1 401 "));
    }
    // Danach auch das richtige Kennwort erst nach der Pause.
    let (head, body) = get(addr, &auth(&status), "/opds/").await;
    assert!(head.starts_with("HTTP/1.1 429 "), "{head}");
    assert!(head.contains("Retry-After: 60"));
    assert!(body.is_empty());
    state.disable().await;
}

#[tokio::test]
async fn profile_switch_ends_the_share() {
    let (_e, mut share, _) = fixture().await;
    let current = Arc::new(std::sync::Mutex::new("profil_a".to_string()));
    let probe: ProfileProbe = {
        let current = current.clone();
        Arc::new(move || Some(current.lock().unwrap().clone()))
    };
    share.profile = Some(("profil_a".into(), probe));
    let mut state = Opds::default();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let status = state.start(listener, share).await.unwrap();
    assert!(status.enabled);
    *current.lock().unwrap() = "profil_b".into();
    assert!(!state.status().await.enabled);
    assert!(TcpStream::connect(addr).await.is_err());
}

#[tokio::test]
async fn profile_switch_from_another_app_closes_on_next_request() {
    let (_e, mut share, _) = fixture().await;
    let current = Arc::new(std::sync::Mutex::new("profil_a".to_string()));
    let probe: ProfileProbe = {
        let current = current.clone();
        Arc::new(move || Some(current.lock().unwrap().clone()))
    };
    share.profile = Some(("profil_a".into(), probe));
    let mut state = Opds::default();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let status = state.start(listener, share).await.unwrap();
    *current.lock().unwrap() = "profil_b".into();
    let mut s = TcpStream::connect(addr).await.unwrap();
    s.write_all(
        format!(
            "GET /opds/ HTTP/1.1\r\nAuthorization: Basic {}\r\n\r\n",
            auth(&status)
        )
        .as_bytes(),
    )
    .await
    .unwrap();
    let mut bytes = vec![];
    let _ = tokio::time::timeout(Duration::from_secs(5), s.read_to_end(&mut bytes)).await;
    assert!(bytes.is_empty());
    tokio::time::timeout(Duration::from_secs(3), async {
        while !state.0.as_ref().unwrap().task.is_finished() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    assert!(!state.status().await.enabled);
}

#[tokio::test]
async fn cancelled_generation_stops_between_books() {
    let (_e, share, _) = fixture().await;
    let ids = BTreeSet::from(["book_1".to_string(), "book_3".to_string()]);
    let cancel = AtomicBool::new(true);
    assert!(publications::list(&share.data, ids.clone(), &cancel).is_none());
    cancel.store(false, Ordering::Relaxed);
    let books = publications::list(&share.data, ids, &cancel).unwrap();
    let book = books.iter().find(|b| b.key == "book_1/page_1").unwrap();
    assert!(book.download("book_1/page_1.epub", &cancel).is_some());
    cancel.store(true, Ordering::Relaxed);
    assert!(book.download("book_1/page_1.epub", &cancel).is_none());
}

#[tokio::test]
async fn feeds_search_and_direct_acquisitions_share_the_same_live_filter() {
    let (e, share, hidden) = fixture().await;
    let base = "http://192.168.1.10:1234/test/";
    let root = share.response(base, "").await.unwrap();
    let nav = xml(&root.1);
    assert!(nav.contains(&format!("collection/{}", share.ids[0])));
    assert!(!nav.contains(&hidden));
    assert!(nav.contains("search.xml"));
    let search = share.response(base, "search.xml").await.unwrap();
    assert!(xml(&search.1).contains(&format!("{base}search?q={{searchTerms}}")));
    let collection = format!("collection/{}", share.ids[0]);
    for route in ["all", "recent", &collection, "search?q=M%C3%84RZ"] {
        let (kind, bytes) = share.response(base, route).await.unwrap();
        assert!(kind.contains("kind=acquisition"));
        let feed = xml(&bytes);
        assert!(feed.contains("http://www.w3.org/2005/Atom"));
        assert!(feed.contains("http://opds-spec.org/acquisition"));
        assert!(feed.contains("A &amp; &lt;B&gt;"));
        assert!(feed.contains("Kurzfassung"));
        assert!(feed.contains("Nur Ton"));
        assert!(!feed.contains(".mp3") && !feed.contains("audio/"));
        assert!(
            !feed.contains("Privat") && !feed.contains("book_2") && !feed.contains("Testabsatz")
        );
        assert_eq!(
            feed.find("Zwei").unwrap() < feed.find("A &amp;").unwrap(),
            route == "recent"
        );
    }
    let result = share.response(base, "search?q=Privat").await.unwrap();
    assert!(!xml(&result.1).contains("<entry>"));
    for route in [
        "book_2/page_2.epub",
        "book_4/page_4.epub",
        "book_1/../page_2.epub",
        "book_3/page_3.pdf",
        &format!("collection/{hidden}"),
    ] {
        assert!(share.response(base, route).await.is_none());
    }
    assert!(share.response(base, "book_1/page_1.pdf").await.unwrap().1 == PDF);
    for (route, expected) in [
        ("book_1/page_1.epub", "Testabsatz"),
        ("book_1/page_1/01ARZ3NDEKTSV4RRFFQ69G5FAV.epub", "Kurztext"),
    ] {
        let (kind, bytes) = share.response(base, route).await.unwrap();
        assert_eq!(kind, "application/epub+zip");
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
        let mut found = false;
        for i in 0..archive.len() {
            let mut file = archive.by_index(i).unwrap();
            if file.name().ends_with(".xhtml") {
                let mut text = String::new();
                std::io::Read::read_to_string(&mut file, &mut text).unwrap();
                found |= text.contains(expected);
                assert!(!text.contains("Intern"));
            }
        }
        assert!(found);
    }
    e.dienst
        .buch_entfernen(&share.ids[0], "book_1")
        .await
        .unwrap();
    assert!(share.response(base, "book_1/page_1.epub").await.is_none());
}

#[tokio::test]
async fn invalid_selection_fails_closed_and_does_not_keep_previous_share() {
    let (_e, mut share, _) = fixture().await;
    let mut state = Opds::default();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    state.start(listener, share.clone()).await.unwrap();
    share.ids.push("../other".into());
    assert!(state.set_collections(share.ids).await.is_err());
    assert!(!state.status().await.enabled);
    assert!(TcpStream::connect(addr).await.is_err());
}

#[tokio::test]
async fn shared_book_cannot_point_at_private_page_or_linked_pdf() {
    let (_e, share, _) = fixture().await;
    let dir = share.data.join("library/book_1");
    let original = dir.join("fassungen/page_1/original/source.pdf");
    fs::hard_link(&original, dir.join("second.pdf")).unwrap();
    assert!(share
        .response("http://test/", "book_1/page_1.pdf")
        .await
        .is_none());
    let mut book = crate::library::sync_read_book(&dir).unwrap();
    book.text.as_mut().unwrap().page_id = "page_2".into();
    crate::library::sync_write_book(&dir, &book).unwrap();
    assert!(share
        .response("http://test/", "book_1/page_2.epub")
        .await
        .is_none());
}

#[tokio::test]
async fn changing_collections_revokes_direct_links_and_empty_selection_stops() {
    let (_e, share, hidden) = fixture().await;
    let mut state = Opds::default();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let status = state.start(listener, share).await.unwrap();
    let url = url::Url::parse(status.url.as_deref().unwrap()).unwrap();
    state.set_collections(vec![hidden]).await.unwrap();
    let (_, bytes) = get(addr, &auth(&status), &format!("{}all", url.path())).await;
    assert!(xml(&bytes).contains("Privat"));
    assert!(get(
        addr,
        &auth(&status),
        &format!("{}book_1/page_1.pdf", url.path())
    )
    .await
    .1
    .is_empty());
    assert!(!state.set_collections(vec![]).await.unwrap().enabled);
    assert!(TcpStream::connect(addr).await.is_err());
}

#[test]
fn password_rotates_after_the_ttl() {
    let start = Instant::now();
    let mut credential = Credential::new(start).unwrap();
    let first = credential.password.clone();
    let expires = credential.expires_ms();
    assert_eq!(
        expires - credential.issued_ms,
        PASSWORD_TTL.as_millis() as i64
    );
    let same = credential
        .current(start + PASSWORD_TTL - Duration::from_secs(1))
        .unwrap();
    assert_eq!(same.password, first);
    let next = credential.current(start + PASSWORD_TTL).unwrap();
    assert_ne!(next.password, first);
    assert_eq!(next.expected, basic(&next.password));
}

#[tokio::test]
async fn rotated_password_replaces_the_old_one() {
    let (_e, share, _) = fixture().await;
    let mut state = Opds::default();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let old = state.start(listener, share).await.unwrap();
    assert!(old.password_expires_ms.is_some());
    // Ablauf simulieren: Ausgabezeit eine Stunde zurückdatieren.
    {
        let session = state.0.as_ref().unwrap();
        let mut c = session.credential.lock().unwrap();
        c.issued = Instant::now() - PASSWORD_TTL;
    }
    let (head, _) = get(addr, &auth(&old), "/opds/").await;
    assert!(head.starts_with("HTTP/1.1 401 "), "{head}");
    let new = state.status().await;
    assert_ne!(new.password, old.password);
    let (head, _) = get(addr, &auth(&new), "/opds/").await;
    assert!(head.starts_with("HTTP/1.1 200 "), "{head}");
    state.disable().await;
}

#[tokio::test]
async fn switching_back_to_the_same_profile_still_ends_the_share() {
    let (_e, mut share, _) = fixture().await;
    let current = Arc::new(std::sync::Mutex::new("profil_a#1".to_string()));
    let probe: ProfileProbe = {
        let current = current.clone();
        Arc::new(move || Some(current.lock().unwrap().clone()))
    };
    share.profile = Some(("profil_a#1".into(), probe));
    let mut state = Opds::default();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    state.start(listener, share).await.unwrap();
    // A → B → A: gleiche Profilkennung, aber neue Sitzungsrevision.
    *current.lock().unwrap() = "profil_a#3".into();
    assert!(!state.status().await.enabled);
}

#[test]
fn epub_generation_stops_between_chapters_when_cancelled() {
    let calls = std::sync::atomic::AtomicUsize::new(0);
    let cancelled = || calls.fetch_add(1, Ordering::Relaxed) >= 1;
    let meta = crate::library_export::epub::EpubMeta {
        id: "urn:test",
        title: "Titel",
        authors: &[],
        language: "de",
        modified: "2026-01-01T00:00:00Z",
    };
    let text = "# Eins\n\nA\n\n# Zwei\n\nB\n\n# Drei\n\nC";
    assert!(crate::library_export::epub::build_cancellable(&meta, text, None, &cancelled).is_err());
    assert!(crate::library_export::epub::build_cancellable(&meta, text, None, &|| false).is_ok());
}
