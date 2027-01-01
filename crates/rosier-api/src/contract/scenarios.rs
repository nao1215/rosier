use serde_json::{Value, from_value, json};

use super::examples;
use crate::{
    API_VERSION, ApiError, BookManifest, CAPABILITY_VERSION, ErrorCode, Item, Kind, Position, Session, Stars, Update,
};

// A server with a single supported major. Even a retired URL returns the
// old error envelope, so the client can explain how to recover.
fn current_session(server: &Value, requested: u16) -> (u16, Value) {
    if server["api_version"] == requested {
        (200, server.clone())
    } else {
        let retired = examples("errors.json")
            .into_iter()
            .find(|e| e.operation == "GET /session" && e.status == 410)
            .expect("an example of GET /session answering 410");
        assert!(!super::openapi()["paths"]["/session"]["get"]["responses"]["410"].is_null());
        (retired.status, retired.response)
    }
}

fn read_session((status, body): (u16, Value)) -> Result<Session, ApiError> {
    if status != 200 {
        return Err(from_value(body).unwrap());
    }
    // Check the major before decoding any fields that might have changed.
    if body["api_version"] != API_VERSION {
        return Err(ApiError { code: ErrorCode::UpgradeRequired, message: "Upgrade Rosier to continue.".into() });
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
        assert!(error.message.contains("Upgrade Rosier"));
    }
}

#[test]
fn hidden_and_missing_items_share_one_external_result() {
    let errors = examples("errors.json");
    let hidden = &errors[0];
    let unknown = &errors[1];
    let items = [(hidden.parameters["item_id"].clone(), false)];
    let lookup = |id: &Value| {
        items
            .iter()
            .find(|(key, visible)| key == id && *visible)
            .ok_or_else(|| ApiError { code: ErrorCode::Unavailable, message: "Resource unavailable.".into() })
    };
    assert_ne!(hidden.parameters, unknown.parameters);
    for request in [hidden, unknown] {
        let error = lookup(&request.parameters["item_id"]).unwrap_err();
        assert_eq!(request.status, 404);
        assert!(request.headers.is_empty());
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
    let before: BookManifest = from_value(book[0].response.clone()).unwrap();
    let after: BookManifest = from_value(book[3].response.clone()).unwrap();
    assert_eq!(before.item_id, after.item_id);
    assert_ne!(before.page_count, after.page_count);
    assert_ne!(before.item_version, after.item_version);
    assert_eq!(book[1].parameters["item_version"], before.item_version);
    assert_eq!(book[2].response["item_version"], after.item_version);
    assert_eq!(book[1].parameters["page"], book[4].parameters["page"]);
    assert_eq!(book[4].parameters["item_version"], after.item_version);
    for page in [&book[1], &book[4]] {
        assert_eq!(page.parameters["item_id"], after.item_id);
        if page.parameters["item_version"] != after.item_version {
            assert_eq!(page.response["code"], "stale");
            assert!(page.headers.is_empty());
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
        assert_eq!(response.headers["Accept-Ranges"], "bytes");
        let Some(range) = response.parameters.get("Range") else {
            assert_eq!(response.status, 200);
            assert!(!response.headers.contains_key("Content-Range"));
            continue;
        };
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

fn precondition<T>(item: &Item, update: &Update<T>) -> Result<(), ErrorCode> {
    if item.item_version != update.item_version {
        return Err(ErrorCode::Stale);
    }
    if item.revision != update.revision {
        return Err(ErrorCode::Conflict);
    }
    Ok(())
}

#[test]
fn reconcile_before_retrying_a_write() {
    let marks = examples("marks.json");
    let mut item: Item = from_value(marks[0].response.clone()).unwrap();
    let favorite: Update<bool> = from_value(marks[1].request.clone()).unwrap();
    precondition(&item, &favorite).unwrap();
    item.favorite = favorite.value;
    item.revision = "r3".into();
    assert_eq!(json!(item), marks[1].response);
    assert_eq!(precondition(&item, &favorite), Err(ErrorCode::Conflict));

    let stale: Update<Stars> = from_value(marks[2].request.clone()).unwrap();
    let error: ApiError = from_value(marks[2].response.clone()).unwrap();
    assert_eq!(precondition(&item, &stale), Err(error.code));
    assert_eq!(json!(item), marks[3].response);
    let fresh: Update<Stars> = from_value(marks[4].request.clone()).unwrap();
    precondition(&item, &fresh).unwrap();
    item.stars = fresh.value;
    item.revision = "r4".into();
    assert_eq!(json!(item), marks[4].response);
    item.item_version = "replacement".into();
    assert_eq!(precondition(&item, &fresh), Err(ErrorCode::Stale));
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
        precondition(&item, &update).unwrap();
        match (item.kind, update.value) {
            (Kind::Book, Position::Page { .. }) | (Kind::Video, Position::Milliseconds { .. }) => {
                assert_eq!(exchange.response["position"], json!(update.value));
                assert_ne!(exchange.response["revision"], item.revision);
            }
            _ => assert_eq!(exchange.response["code"], "unsupported"),
        }
    }
}

#[test]
fn writes_require_tokens_and_bounded_values() {
    let mut request = json!({"item_version":"c7","revision":"r2","value":5});
    assert!(from_value::<Update<Stars>>(request.clone()).is_ok());
    request["value"] = json!(6);
    assert!(from_value::<Update<Stars>>(request.clone()).is_err());
    request["value"] = json!(false);
    for key in ["revision", "item_version", "value"] {
        let mut missing = request.clone();
        missing.as_object_mut().unwrap().remove(key);
        assert!(from_value::<Update<bool>>(missing).is_err());
    }
}
