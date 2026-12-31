use super::*;
use crate::http::{
    Admission, Networks, Service, Workers, routes,
    tests::{get, post_body, read as response},
};
use axum::{
    body::to_bytes,
    extract::Request,
    http::{StatusCode, header},
};
use std::time::Duration;
use tokio::runtime::Builder;
use tower::ServiceExt;

fn selected(mut request: Request, id: &str) -> Request {
    request
        .headers_mut()
        .append("viafold-graph", id.parse().unwrap());
    request
}

fn service(graphs: Arc<Directory>) -> Arc<Service> {
    Arc::new(Service {
        networks: Networks::Multiple(graphs),
        workers: Workers::new(2),
        admission: Admission::new(2, None),
        query_timeout: None,
    })
}

fn run(test: impl Future<Output = ()>) {
    Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(test);
}

#[test]
fn identify_cold_graph_errors_only_after_selection_and_recover_after_replacement() {
    run(async {
        let folder = Folder::new();
        let graphs = Arc::new(folder.directory(folder.config(RESIDENT + EXTRA, &["one"])));
        let app = routes(service(graphs.clone()), 8080);
        let path = folder.path("one");
        let probe = || selected(get("/v1/info"), "one");
        let mut bad = [0; 64];
        bad[..8].copy_from_slice(b"\x89VIAFOLD");
        bad[8..12].copy_from_slice(&0u32.to_le_bytes());
        bad[16..23].copy_from_slice(b"private");
        for (contents, code) in [
            (None, "graph_missing"),
            (Some(b"PK\x03\x04private".as_slice()), "graph_archive"),
            (Some(bad.as_slice()), "graph_version"),
            (Some(b"private"), "graph_unreadable"),
        ] {
            if let Some(data) = contents {
                fs::write(&path, data).unwrap();
            }
            let request = selected(post_body(r#"{"op":"info"}"#), "one");
            for q in [probe(), request] {
                let r = app.clone().oneshot(q).await.unwrap();
                assert_eq!(r.status(), StatusCode::SERVICE_UNAVAILABLE);
                assert_eq!(r.headers()["viafold-error"], code);
                let advice = r.headers()["viafold-recovery"].to_str().unwrap();
                assert!(!advice.is_empty() && !advice.contains("private"));
                assert_eq!(
                    to_bytes(r.into_body(), 1024).await.unwrap(),
                    &br#"{"error":"snapshot unavailable"}"#[..]
                );
            }
            assert!(!graphs.ready(A));
            assert_eq!(free(&graphs), RESIDENT + EXTRA);
        }
        let query = selected(post_body(r#"{"op":"private"}"#), "one");
        let rejected = app.clone().oneshot(query).await.unwrap();
        assert_eq!(rejected.status(), StatusCode::BAD_REQUEST);
        assert_eq!(rejected.headers()["viafold-error"], "invalid_query");
        assert!(!graphs.ready(A));
        let unknown = app
            .clone()
            .oneshot(selected(get("/v1/info"), "missing"))
            .await
            .unwrap();
        assert_eq!(unknown.status(), StatusCode::NOT_FOUND);
        assert!(!unknown.headers().contains_key("viafold-error"));
        folder.save("one", "good");
        response(&app, probe(), StatusCode::OK).await;
        assert!(graphs.ready(A));
    });
}

#[test]
fn validate_names_before_admission_without_disclosing_paths_or_loading() {
    run(async {
        let folder = Folder::new();
        let graphs = Arc::new(folder.graphs(2 * RESIDENT + EXTRA));
        let state = service(graphs.clone());
        let app = routes(state.clone(), 8080);
        let full = state.admission.reserve_all(2).await;
        for path in ["/healthz", "/readyz"] {
            response(&app, get(path), StatusCode::OK).await;
        }
        let info = || get("/v1/info");
        let probe = || get("/readyz");
        let query = || post_body(r#"{"op":"info"}"#);
        for bad in [
            info(),
            selected(info(), "."),
            selected(info(), ""),
            selected(info(), "one,two"),
            selected(selected(info(), "one"), "one"),
        ] {
            response(&app, bad, StatusCode::BAD_REQUEST).await;
        }
        for request in [info(), probe(), query()] {
            let got = response(&app, selected(request, "Unknown"), StatusCode::NOT_FOUND).await;
            assert_eq!(got, br#"{"error":"unknown graph"}"#);
        }
        let bad = app
            .clone()
            .oneshot(selected(query(), "../../hidden"))
            .await
            .unwrap();
        assert_eq!(bad.status(), StatusCode::BAD_REQUEST);
        assert_eq!(bad.headers()[header::CONNECTION], "close");
        assert_eq!(
            to_bytes(bad.into_body(), 1024).await.unwrap(),
            &br#"{"error":"invalid graph selection"}"#[..]
        );
        response(
            &app,
            selected(info(), "one"),
            StatusCode::SERVICE_UNAVAILABLE,
        )
        .await;
        drop(full);
        response(
            &app,
            selected(probe(), "one"),
            StatusCode::SERVICE_UNAVAILABLE,
        )
        .await;
        response(
            &app,
            selected(post_body("malformed"), "one"),
            StatusCode::BAD_REQUEST,
        )
        .await;
        assert!(!graphs.ready(A));
        let first = response(&app, selected(info(), "one"), StatusCode::OK).await;
        let second = response(&app, selected(query(), "one"), StatusCode::OK).await;
        assert_eq!(first, second);
        response(&app, selected(probe(), "one"), StatusCode::OK).await;
        assert!(!graphs.ready(B));
        fs::remove_file(folder.path("two")).unwrap();
        let failed = response(
            &app,
            selected(info(), "two"),
            StatusCode::SERVICE_UNAVAILABLE,
        )
        .await;
        assert_eq!(failed, br#"{"error":"snapshot unavailable"}"#);
        assert!(graphs.ready(A));
    })
}

#[test]
fn a_reader_holds_one_revision_and_disconnection_returns_memory_and_worker() {
    run(async {
        let folder = Folder::new();
        let graphs = Arc::new(folder.graphs(RESIDENT + EXTRA));
        let state = service(graphs.clone());
        let app = routes(state.clone(), 8080);
        let bulk = json!({"op":"snap","points":vec![[-77.05,38.9];4096]}).to_string();
        let held = app
            .clone()
            .oneshot(selected(post_body(bulk), "one"))
            .await
            .unwrap();
        assert_eq!(held.status(), StatusCode::OK);
        let free_before = free(&graphs);
        let refusal = response(
            &app,
            selected(get("/v1/info"), "two"),
            StatusCode::SERVICE_UNAVAILABLE,
        )
        .await;
        assert_eq!(refusal, br#"{"error":"graph capacity unavailable"}"#);
        assert_eq!(free_before, LOAD);
        assert_eq!(free(&graphs), free_before);
        assert!(graphs.ready(A));
        assert!(!graphs.ready(B));
        drop(held);
        let all = tokio::time::timeout(Duration::from_secs(5), state.admission.reserve_all(2))
            .await
            .unwrap();
        assert_eq!(free(&graphs), EXTRA);
        drop(all);
        response(&app, selected(get("/v1/info"), "two"), StatusCode::OK).await;
        assert!(!graphs.ready(A));
        assert!(graphs.ready(B));
    });
}

#[test]
fn single_graph_servers_reject_a_selector_instead_of_routing_on_the_wrong_network() {
    run(async {
        let dir = Folder::new();
        dir.save("one", "first");
        let engine = crate::live::Graph::load(&dir.path("one"), Default::default()).unwrap();
        let app = routes(
            Arc::new(Service {
                networks: Networks::Single(Arc::new(engine)),
                workers: Workers::new(1),
                admission: Admission::new(1, None),
                query_timeout: None,
            }),
            8080,
        );
        for req in [
            get("/readyz"),
            get("/v1/info"),
            post_body(r#"{"op":"info"}"#),
        ] {
            response(&app, selected(req, "unknown"), StatusCode::BAD_REQUEST).await;
        }
        response(&app, get("/v1/info"), StatusCode::OK).await;
    })
}

#[test]
fn buffer_reservations_grow_with_each_worker_and_each_accepted_connection() {
    let dir = Folder::new();
    let config = Config::parse(&[]).unwrap();
    let file = dir.path("plan");
    let buffers = 2 * wire::MAX_LINE + 2 * output::CHUNK as u64 + 128 * output::QUEUED_BYTES as u64;
    let bytes = RESIDENT + EXTRA;
    let plan = dir.config(bytes + buffers, &["one"]);
    fs::write(&file, serde_json::to_vec(&plan).unwrap()).unwrap();
    let graphs = Directory::open(&file, &config).unwrap();
    assert_eq!(free(&graphs), bytes);
    assert_eq!(graphs.keys().count(), 1);
    for (flag, value) in [("--workers", "2"), ("--max-connections", "129")] {
        let larger = Config::parse(&[flag.into(), value.into()]).unwrap();
        assert!(Directory::open(&file, &larger).is_err());
    }
}

#[test]
fn graph_limits_cover_info_and_streams_without_blocking_other_ids() {
    run(async {
        let folder = Folder::new();
        folder.save("one", "one");
        folder.save("two", "two");
        let mut plan = folder.config(2 * RESIDENT + 2 * EXTRA, &["one", "two"]);
        plan["graphs"][0]["admission"] = json!({"workers":1,"max_queued":0});
        let graphs = Arc::new(folder.directory(plan));
        let state = service(graphs.clone());
        let app = routes(state.clone(), 8080);
        let bulk = json!({"op":"snap","points":vec![[-77.05,38.9];4096]}).to_string();
        let held = app
            .clone()
            .oneshot(selected(post_body(bulk), "one"))
            .await
            .unwrap();
        assert_eq!(held.status(), StatusCode::OK);
        let snapshot = free(&graphs);
        for request in [get("/v1/info"), post_body("invalid")] {
            let refusal = response(
                &app,
                selected(request, "one"),
                StatusCode::SERVICE_UNAVAILABLE,
            )
            .await;
            assert_eq!(refusal, br#"{"error":"all query slots busy"}"#);
            assert_eq!(free(&graphs), snapshot);
        }
        response(&app, selected(get("/readyz"), "one"), StatusCode::OK).await;
        response(&app, selected(get("/v1/info"), "two"), StatusCode::OK).await;
        drop(held);
        let workers = tokio::time::timeout(Duration::from_secs(5), state.admission.reserve_all(2))
            .await
            .unwrap();
        drop(workers);
        response(&app, selected(get("/v1/info"), "one"), StatusCode::OK).await;
    });
}
