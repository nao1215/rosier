use serde_json::{Value, from_value, json};

use super::examples;
use crate::{
    API_VERSION, ApiError, BookManifest, CAPABILITY_VERSION, ErrorCode, Item, Kind, Position, Session, Stars, Update,
};

// A retired URL still returns Problem Details so the client can explain how to recover.
fn current_session(server: &Value, requested: u16) -> (u16, Value) {
    if server["api_version"] == requested {
        (200, server.clone())
    } else {
        let retired = examples("errors.json")
            .into_iter()
            .find(|e| e.operation == "GET /sessions/current" && e.status == 410)
            .expect("an example of GET /sessions/current answering 410");
        assert!(!super::openapi()["paths"]["/sessions/current"]["get"]["responses"]["410"].is_null());
        (retired.status, retired.response)
    }
}

fn read_session((status, body): (u16, Value)) -> Result<Session, ApiError> {
    if status != 200 {
        return Err(from_value(body).unwrap());
    }
    // Check the major before decoding any fields that might have changed.
    if body["api_version"] != API_VERSION {
        return Err(ApiError {
            problem_type: "/api/v1/problems/upgrade_required".into(),
            title: "Upgrade required".into(),
            status: 410,
            detail: Some("Upgrade Rosier to continue.".into()),
            code: ErrorCode::UpgradeRequired,
        });
    }
    Ok(from_value(body).unwrap())
}

#[test]
fn older_client_accepts_additions_to_the_same_major() {
    let mut newer = examples("sessions.json").remove(0).response;
    assert_eq!(newer["api_version"], API_VERSION);
    assert_eq!(newer["capability_version"], CAPABILITY_VERSION);
    newer["capability_version"] = json!(CAPABILITY_VERSION + 1);
    newer["allowed_operations"].as_array_mut().unwrap().push(json!("newOperation"));
    let known = newer.clone();
    newer["media"]["new_format"] = json!(true);
    newer["new_field"] = json!("optional");

    let older = read_session(current_session(&newer, API_VERSION)).unwrap();
    assert_eq!(json!(older), known);
}

#[test]
fn incompatible_major_gives_an_actionable_upgrade_error() {
    let newer = json!({"api_version": API_VERSION + 1});
    let retired = current_session(&newer, API_VERSION);
    assert_eq!(retired.0, 410);
    for response in [retired, (200, newer)] {
        let error = read_session(response).unwrap_err();
        assert_eq!(error.code, ErrorCode::UpgradeRequired);
        assert!(error.detail.unwrap().contains("Upgrade Rosier"));
    }
}

#[test]
fn hidden_and_missing_items_share_one_external_result() {
    let errors = examples("errors.json");
    let hidden = &errors[0];
    let unknown = &errors[1];
    let items = [(hidden.parameters["item_id"].clone(), false)];
    let lookup = |id: &Value| {
        items.iter().find(|(key, visible)| key == id && *visible).ok_or_else(|| ApiError {
            problem_type: "/api/v1/problems/unavailable".into(),
            title: "Resource unavailable.".into(),
            status: 404,
            detail: None,
            code: ErrorCode::Unavailable,
        })
    };
    assert_ne!(hidden.parameters, unknown.parameters);
    for request in [hidden, unknown] {
        let error = lookup(&request.parameters["item_id"]).unwrap_err();
        assert_eq!(request.status, 404);
        assert_eq!(json!(request.headers), json!({"Content-Type": "application/problem+json"}));
        assert_eq!(request.response, json!(error));
    }
}

#[test]
fn paging_resumes_after_the_id_tie_break_and_restarts_on_stale() {
    let library = examples("library.json");
    let (first, second) = (&library[0].response, &library[1].response);
    assert_eq!(first["next_cursor"], library[1].parameters["cursor"]);
    assert_eq!(first["sources"][0]["name"], second["sources"][0]["name"]);
    assert!(first["sources"][0]["id"].as_str().unwrap() < second["sources"][0]["id"].as_str().unwrap());
    assert!(second.get("next_cursor").is_none());
    assert_eq!(library[2].response["next_cursor"], library[3].parameters["cursor"]);
    assert_eq!(library[3].response["code"], "stale");
    assert!(!library[4].parameters.contains_key("cursor"));
}

#[test]
fn a_page_number_cannot_silently_select_different_content() {
    let book = examples("changed-book.json");
    let (old_page, new_page) = (&book[2], &book[5]);
    let before: BookManifest = from_value(book[0].response.clone()).unwrap();
    let after: BookManifest = from_value(book[4].response.clone()).unwrap();
    assert_eq!(before.item_id, after.item_id);
    assert_ne!(before.page_count, after.page_count);
    assert_ne!(before.item_version, after.item_version);
    assert_eq!(old_page.parameters["item_version"], before.item_version);
    assert_eq!(book[3].response["item_version"], after.item_version);
    assert_eq!(old_page.parameters["page"], new_page.parameters["page"]);
    assert_eq!(new_page.parameters["item_version"], after.item_version);
    for page in [old_page, new_page] {
        assert_eq!(page.parameters["item_id"], after.item_id);
        if page.parameters["item_version"] != after.item_version {
            assert_eq!(page.response["code"], "stale");
            assert_eq!(page.status, 409);
            assert!(!page.headers.contains_key("Cache-Control"));
        } else {
            assert_eq!(page.status, 200);
            assert_eq!(page.headers["Content-Type"], "image/jpeg");
        }
    }
}

#[test]
fn video_seeks_return_exactly_the_requested_bytes_or_the_current_length() {
    let media = examples("media.json");
    let videos: Vec<_> = media.iter().filter(|e| e.operation.ends_with("/video")).collect();
    let length = videos[0].headers["Content-Length"].as_u64().unwrap();
    for response in videos {
        let Some(range) = response.parameters.get("Range") else {
            assert_eq!(response.status, 200);
            assert!(!response.headers.contains_key("Content-Range"));
            continue;
        };
        assert_eq!(response.headers["Accept-Ranges"], "bytes");
        let (left, right) = range.as_str().unwrap().strip_prefix("bytes=").unwrap().split_once('-').unwrap();
        let (start, end) = match (left, right) {
            ("", suffix) => (length.saturating_sub(suffix.parse().unwrap()), length - 1),
            (start, "") => (start.parse().unwrap(), length - 1),
            (start, end) => (start.parse().unwrap(), end.parse::<u64>().unwrap().min(length - 1)),
        };
        if start >= length {
            assert_eq!(response.status, 416);
            assert_eq!(response.headers["Content-Range"], format!("bytes */{length}"));
        } else {
            assert_eq!(response.status, 206);
            assert_eq!(response.headers["Content-Range"], format!("bytes {start}-{end}/{length}"));
            assert_eq!(response.headers["Content-Length"], end - start + 1);
        }
    }
}

#[test]
fn changed_content_and_changed_marks_give_distinct_precondition_failures() {
    let library = examples("library.json");
    let book = examples("changed-book.json");
    let marks = examples("marks.json");
    for (before, write, after, code) in [
        (&library[2].response["items"][0], &book[1], &book[3].response, ErrorCode::Stale),
        (&marks[0].response, &marks[2], &marks[3].response, ErrorCode::Conflict),
    ] {
        assert_eq!(before["id"], write.parameters["item_id"]);
        assert_eq!(before["id"], after["id"]);
        assert_eq!(write.parameters["If-Match"], before["etag"]);
        assert_ne!(before["etag"], after["etag"]);
        assert_eq!(before["item_version"] != after["item_version"], code == ErrorCode::Stale);
        assert_eq!(write.status, 412);
        assert_eq!(write.response["code"], json!(code));
    }
}

#[test]
fn reconcile_before_retrying_a_write() {
    let marks = examples("marks.json");
    let mut item: Item = from_value(marks[0].response.clone()).unwrap();
    let favorite: Update<bool> = from_value(marks[1].request.clone()).unwrap();
    assert_eq!(marks[1].parameters["If-Match"], item.etag);
    item.favorite = favorite.value;
    assert_ne!(marks[1].headers["ETag"], item.etag);
    item.etag = from_value(marks[1].headers["ETag"].clone()).unwrap();
    assert_eq!(json!(item), marks[1].response);

    // The failed write changed nothing. Retry the desired value with the fresh tag.
    assert_eq!(json!(item), marks[3].response);
    assert_eq!(marks[2].request, marks[4].request);
    assert_eq!(marks[4].parameters["If-Match"], item.etag);
    let fresh: Update<Stars> = from_value(marks[4].request.clone()).unwrap();
    item.stars = fresh.value;
    assert_ne!(marks[4].headers["ETag"], item.etag);
    item.etag = from_value(marks[4].headers["ETag"].clone()).unwrap();
    assert_eq!(json!(item), marks[4].response);
}

#[test]
fn position_writes_use_the_unit_of_the_target_item() {
    let library = examples("library.json");
    let book = &library[2].response["items"][0];
    let video = &library.last().unwrap().response;
    let marks = examples("marks.json");
    let image = &marks[4].response;
    for (prior, exchange) in [book, video, image].into_iter().zip(&marks[5..]) {
        let item: Item = from_value(prior.clone()).unwrap();
        let update: Update<Position> = from_value(exchange.request.clone()).unwrap();
        assert_eq!(exchange.parameters["item_id"], item.id);
        assert_eq!(exchange.parameters["If-Match"], item.etag);
        match (item.kind, update.value) {
            (Kind::Book, Position::Page { .. }) | (Kind::Video, Position::Milliseconds { .. }) => {
                assert_eq!(exchange.response["position"], json!(update.value));
                assert_ne!(exchange.response["etag"], item.etag);
                assert_eq!(exchange.response["item_version"], item.item_version);
            }
            _ => assert_eq!(exchange.response["code"], "unsupported"),
        }
    }
}

#[test]
fn writes_accept_only_a_bounded_value_in_the_body() {
    assert!(from_value::<Update<Stars>>(json!({"value":5})).is_ok());
    for invalid in
        [json!({}), json!({"value":6}), json!({"value":1,"revision":"r2"}), json!({"value":1,"item_version":"c7"})]
    {
        assert!(from_value::<Update<Stars>>(invalid).is_err());
    }
}
