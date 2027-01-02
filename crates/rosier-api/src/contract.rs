//! The fixture envelope is test-only. The two hosts will share the JSON types.
use std::collections::BTreeSet;
use std::fs;

use schemars::{JsonSchema, generate::SchemaSettings};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Map, Value, json};

use super::{
    API_VERSION, ApiError, BookManifest, ErrorCode, Item, ItemPage, Kind, Login, Position, Session, SourcePage, Stars,
    Update,
};

mod scenarios;

const DOCS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/api/v1");
const PROBLEM_JSON: &str = "application/problem+json";

fn openapi() -> Value {
    serde_json::from_slice(&fs::read(format!("{DOCS}/openapi.json")).unwrap()).unwrap()
}

fn path_operations(item: &Value) -> impl Iterator<Item = (&'static str, &Value)> {
    ["get", "put", "post", "delete", "options", "head", "patch", "trace"]
        .into_iter()
        .filter_map(|method| item.get(method).map(|op| (method, op)))
}

#[test]
fn openapi_matches_the_wire_types() {
    // OpenAPI 3.1 uses JSON Schema 2020-12. Describe what each peer sends,
    // including optional fields skipped by serde and every nested definition.
    let mut generator = SchemaSettings::draft2020_12()
        .for_serialize()
        .with(|settings| settings.definitions_path = "/components/schemas".into())
        .into_generator();
    let mut schemas = Map::new();
    for (name, schema) in [
        ("Login", Login::json_schema(&mut generator)),
        ("Session", Session::json_schema(&mut generator)),
        ("SourcePage", SourcePage::json_schema(&mut generator)),
        ("ItemPage", ItemPage::json_schema(&mut generator)),
        ("BookManifest", BookManifest::json_schema(&mut generator)),
        ("SetFavorite", Update::<bool>::json_schema(&mut generator)),
        ("SetStars", Update::<Stars>::json_schema(&mut generator)),
        ("SetPosition", Update::<Position>::json_schema(&mut generator)),
        ("ApiError", ApiError::json_schema(&mut generator)),
    ] {
        schemas.insert(name.to_owned(), json!(schema));
    }
    schemas.extend(generator.take_definitions(true));
    if let Ok(path) = std::env::var("ROSIER_API_SCHEMAS") {
        fs::write(path, serde_json::to_string_pretty(&schemas).unwrap()).unwrap();
    }
    let doc = openapi();
    assert_eq!(doc["servers"][0]["url"], format!("/api/v{API_VERSION}"));
    let declared = doc["components"]["schemas"].as_object().unwrap();
    for (name, schema) in &schemas {
        assert_eq!(declared.get(name), Some(schema), "schema drift in {name}");
    }
    assert_eq!(declared.len(), schemas.len(), "unregistered component schema");
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Exchange {
    operation: String,
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    parameters: Map<String, Value>,
    #[serde(default, skip_serializing_if = "Value::is_null")]
    request: Value,
    status: u16,
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    headers: Map<String, Value>,
    #[serde(default, skip_serializing_if = "Value::is_null")]
    response: Value,
}

fn examples(name: &str) -> Vec<Exchange> {
    let bytes = fs::read(format!("{DOCS}/examples/{name}")).unwrap();
    let exchanges: Vec<Exchange> = serde_json::from_slice(&bytes).unwrap();
    assert!(!exchanges.is_empty());
    assert_eq!(json!(exchanges), serde_json::from_slice::<Value>(&bytes).unwrap());
    exchanges
}

// Stand in for Web receiving parsed JSON and Android receiving UTF-8 bytes.
// Equality catches extra fields that a forward-compatible reader would ignore.
fn round_trip<T: DeserializeOwned + Serialize>(body: &Value) {
    let web: T = serde_json::from_value(body.clone()).unwrap();
    let android: T = serde_json::from_slice(&serde_json::to_vec(body).unwrap()).unwrap();
    assert_eq!(json!(web), *body);
    assert_eq!(json!(android), *body);
}

// The keywords the generated schemas use. Serde checks shapes, not bounds,
// so an example outside a documented range fails here instead.
fn conforms(doc: &Value, schema: &Value, value: &Value, at: &str) {
    if let Some(reference) = schema["$ref"].as_str() {
        let target = doc.pointer(reference.strip_prefix('#').unwrap()).unwrap();
        return conforms(doc, target, value, at);
    }
    if let Some(choices) = schema["oneOf"].as_array() {
        let fits = |choice: &Value| std::panic::catch_unwind(|| conforms(doc, choice, value, at)).is_ok();
        assert_eq!(choices.iter().filter(|c| fits(c)).count(), 1, "{at} must match one choice");
    }
    if !schema["const"].is_null() {
        assert_eq!(value, &schema["const"], "{at}");
    }
    if let Some(excluded) = schema["not"].get("const") {
        assert_ne!(value, excluded, "{at}");
    }
    if let Some(choices) = schema["enum"].as_array() {
        assert!(choices.contains(value), "{at}");
    }
    let types: Vec<&str> = match &schema["type"] {
        Value::String(one) => vec![one.as_str()],
        Value::Array(many) => many.iter().map(|t| t.as_str().unwrap()).collect(),
        _ => vec![],
    };
    if !types.is_empty() {
        let kind = match value {
            Value::Null => "null",
            Value::Bool(_) => "boolean",
            Value::Number(n) if n.is_u64() || n.is_i64() => "integer",
            Value::Number(_) => "number",
            Value::String(_) => "string",
            Value::Array(_) => "array",
            Value::Object(_) => "object",
        };
        assert!(types.contains(&kind) || (kind == "integer" && types.contains(&"number")), "{at} is {kind}");
    }
    if let Some(n) = value.as_f64() {
        assert!(schema["minimum"].as_f64().is_none_or(|min| n >= min), "{at} below minimum");
        assert!(schema["maximum"].as_f64().is_none_or(|max| n <= max), "{at} above maximum");
    }
    if let Some(text) = value.as_str() {
        let n = text.chars().count() as u64;
        assert!(schema["minLength"].as_u64().is_none_or(|min| n >= min), "{at} too short");
        assert!(schema["maxLength"].as_u64().is_none_or(|max| n <= max), "{at} too long");
        if let Some(pattern) = schema["pattern"].as_str() {
            assert!(regex::Regex::new(pattern).unwrap().is_match(text), "{at} must match {pattern}");
        }
    }
    if let Some(list) = value.as_array() {
        assert!(schema["maxItems"].as_u64().is_none_or(|max| list.len() as u64 <= max), "{at} too long");
        for (i, item) in list.iter().enumerate() {
            conforms(doc, &schema["items"], item, &format!("{at}[{i}]"));
        }
    }
    if let Some(fields) = value.as_object() {
        for name in schema["required"].as_array().into_iter().flatten() {
            assert!(fields.contains_key(name.as_str().unwrap()), "{at} lacks {name}");
        }
        for (name, field) in fields {
            match schema["properties"].get(name) {
                Some(property) => conforms(doc, property, field, &format!("{at}.{name}")),
                None => assert_ne!(schema["additionalProperties"], false, "{at} has {name}"),
            }
        }
    }
}

fn check_body(doc: &Value, content: &Value, body: &Value) {
    let Some(media) = content.get("application/json").or_else(|| content.get(PROBLEM_JSON)) else {
        assert!(body.is_null());
        return;
    };
    let name = media["schema"]["$ref"].as_str().unwrap();
    conforms(doc, &media["schema"], body, name);
    match name.strip_prefix("#/components/schemas/").unwrap() {
        "Login" => round_trip::<Login>(body),
        "Session" => round_trip::<Session>(body),
        "SourcePage" => round_trip::<SourcePage>(body),
        "ItemPage" => round_trip::<ItemPage>(body),
        "Item" => round_trip::<Item>(body),
        "BookManifest" => round_trip::<BookManifest>(body),
        "SetFavorite" => round_trip::<Update<bool>>(body),
        "SetStars" => round_trip::<Update<Stars>>(body),
        "SetPosition" => round_trip::<Update<Position>>(body),
        "ApiError" => round_trip::<ApiError>(body),
        _ => panic!("unregistered body {name}"),
    }
}

fn resolve<'a>(doc: &'a Value, reference: &Value) -> &'a Value {
    let pointer = reference["$ref"].as_str().unwrap().strip_prefix('#').unwrap();
    doc.pointer(pointer).unwrap()
}

// Parameters and HTTP headers are scalars outside the generated body schemas.
fn check_scalar(doc: &Value, schema: &Value, value: &Value, name: &str) {
    conforms(doc, schema, value, name);
    match schema["$ref"].as_str() {
        Some("#/components/schemas/Kind") => round_trip::<Kind>(value),
        Some("#/components/schemas/Stars") => round_trip::<Stars>(value),
        _ => assert!(value.is_string() || value.is_u64() || value.is_boolean(), "{name}"),
    }
}

fn check_exchange(doc: &Value, operation: &Value, mut example: Exchange) {
    for reference in operation["parameters"].as_array().into_iter().flatten() {
        let parameter = resolve(doc, reference);
        let name = parameter["name"].as_str().unwrap();
        if example.status == 428 && name == "If-Match" {
            assert!(!example.parameters.contains_key(name));
            continue;
        }
        if let Some(value) = example.parameters.remove(name) {
            if example.status == 400 && name == "limit" {
                assert!(value.as_u64().unwrap() > parameter["schema"]["maximum"].as_u64().unwrap());
            } else {
                check_scalar(doc, &parameter["schema"], &value, name);
            }
        } else {
            assert_ne!(parameter["required"], true, "missing {name}");
        }
    }
    assert!(example.parameters.is_empty(), "unknown parameters {:?}", example.parameters);
    check_body(doc, &operation["requestBody"]["content"], &example.request);

    let response = resolve(doc, &operation["responses"][example.status.to_string()]);
    check_body(doc, &response["content"], &example.response);
    if example.status >= 400 {
        assert_eq!(example.headers.remove("Content-Type").unwrap(), PROBLEM_JSON);
        assert_eq!(
            example.response["type"],
            format!("/api/v{API_VERSION}/problems/{}", example.response["code"].as_str().unwrap())
        );
        let error: ApiError = serde_json::from_value(example.response).unwrap();
        assert_eq!(example.status, error.status);
        assert_eq!(example.status, status(error.code, example.operation.starts_with("PUT ")));
    } else if let Some(tag) = example.response.get("etag") {
        assert_eq!(&example.headers["ETag"], tag);
    } else if !matches!(example.status, 204 | 304) && example.response.is_null() {
        let mime = example.headers.remove("Content-Type").unwrap();
        assert_eq!(response["content"][mime.as_str().unwrap()]["schema"]["format"], "binary");
    }
    if let Some(headers) = response["headers"].as_object() {
        for (name, reference) in headers {
            let header = resolve(doc, reference);
            if let Some(value) = example.headers.remove(name) {
                check_scalar(doc, &header["schema"], &value, name);
            } else {
                assert_ne!(header["required"], true, "missing {name}");
            }
        }
    }
    assert!(example.headers.is_empty(), "unexpected headers {:?}", example.headers);
}

fn status(code: ErrorCode, write: bool) -> u16 {
    match code {
        ErrorCode::Invalid => 400,
        ErrorCode::Unauthenticated => 401,
        ErrorCode::Unavailable => 404,
        ErrorCode::Stale if !write => 409,
        ErrorCode::UpgradeRequired => 410,
        ErrorCode::Stale | ErrorCode::Conflict => 412,
        ErrorCode::RangeNotSatisfiable => 416,
        ErrorCode::Unsupported => 422,
        ErrorCode::PreconditionRequired => 428,
        ErrorCode::RateLimited => 429,
        ErrorCode::Internal => 500,
        ErrorCode::Busy => 503,
    }
}

#[test]
fn every_example_round_trips_and_covers_the_contract() {
    let doc = openapi();
    assert_eq!(doc["security"], json!([{"session": []}, {"bearer": []}]));
    let mut missing = BTreeSet::new();
    let mut errors = BTreeSet::new();
    let mut codes: BTreeSet<_> = doc["components"]["schemas"]["ErrorCode"]["oneOf"]
        .as_array()
        .unwrap()
        .iter()
        .map(|variant| variant["const"].as_str().unwrap())
        .collect();
    for (path, item) in doc["paths"].as_object().unwrap() {
        for (method, operation) in path_operations(item) {
            let name = format!("{} {path}", method.to_uppercase());
            assert_eq!(
                operation.get("security").cloned(),
                match name.as_str() {
                    "POST /sessions" | "POST /sessions/native" => Some(json!([])),
                    "POST /sessions/renew" => Some(json!([{"bearer": []}])),
                    _ => None,
                }
            );
            for (status, reference) in operation["responses"].as_object().unwrap() {
                if status.starts_with('2') || status == "304" {
                    missing.insert((name.clone(), status.parse::<u16>().unwrap()));
                } else {
                    errors.insert(status.parse::<u16>().unwrap());
                    assert_eq!(
                        resolve(&doc, reference)["content"],
                        json!({PROBLEM_JSON: {"schema": {"$ref": "#/components/schemas/ApiError"}}}),
                        "{name} {status}"
                    );
                }
            }
        }
    }
    for file in fs::read_dir(format!("{DOCS}/examples")).unwrap() {
        let file = file.unwrap().file_name();
        for example in examples(file.to_str().unwrap()) {
            eprintln!("{file:?} {} {}", example.operation, example.status);
            let (method, path) = example.operation.split_once(' ').unwrap();
            let operation = &doc["paths"][path][method.to_lowercase()];
            missing.remove(&(example.operation.clone(), example.status));
            errors.remove(&example.status);
            if example.status >= 400 {
                codes.remove(example.response["code"].as_str().unwrap());
            }
            check_exchange(&doc, operation, example);
        }
    }
    assert!(missing.is_empty(), "missing success examples {missing:?}");
    assert!(errors.is_empty(), "missing error examples {errors:?}");
    assert!(codes.is_empty(), "missing error codes {codes:?}");
}

#[test]
fn all_mark_writes_require_the_same_strong_item_validator() {
    let doc = openapi();
    let components = &doc["components"];
    let etag = &components["headers"]["ETag"];
    let if_match = &components["parameters"]["IfMatch"];
    assert_eq!(if_match["name"], "If-Match");
    assert_eq!(if_match["in"], "header");
    assert_eq!(if_match["required"], true);
    assert_eq!(if_match["schema"], etag["schema"]);
    let field = &components["schemas"]["Item"]["properties"]["etag"];
    assert_eq!(etag["schema"]["pattern"], field["pattern"]);
    assert_eq!(etag["schema"]["maxLength"], field["maxLength"]);
    let pattern = regex::Regex::new(field["pattern"].as_str().unwrap()).unwrap();
    for invalid in ["*", "bare", r#"W/"weak""#, r#""one", "two""#] {
        assert!(!pattern.is_match(invalid));
    }
    for mark in ["favorite", "stars", "position"] {
        let put = &doc["paths"][format!("/items/{{item_id}}/{mark}")]["put"];
        assert!(put["parameters"].as_array().unwrap().iter().any(|p| resolve(&doc, p) == if_match));
        assert!(put["responses"]["409"].is_null());
        assert_eq!(resolve(&doc, &put["responses"]["412"]), &components["responses"]["PreconditionFailed"]);
        assert_eq!(resolve(&doc, &put["responses"]["428"]), &components["responses"]["PreconditionRequired"]);
    }
}

#[test]
fn versioned_media_is_immutable_only_on_success() {
    let doc = openapi();
    let version = &doc["components"]["parameters"]["Version"];
    assert_eq!(version["name"], "item_version");
    assert_eq!(version["in"], "query");
    assert_eq!(version["required"], true);
    for methods in doc["paths"].as_object().unwrap().values() {
        let get = &methods["get"];
        if get["tags"][0] != "Media" {
            continue;
        }
        assert!(get["parameters"].as_array().unwrap().iter().any(|p| resolve(&doc, p) == version));
        for (status, reference) in get["responses"].as_object().unwrap() {
            let headers = &resolve(&doc, reference)["headers"];
            if status.starts_with('2') {
                assert_eq!(
                    resolve(&doc, &headers["Cache-Control"])["schema"]["const"],
                    "private, max-age=300, immutable"
                );
                assert_eq!(resolve(&doc, &headers["Vary"])["schema"]["const"], "Cookie");
            } else {
                assert!(headers["Cache-Control"].is_null());
            }
        }
    }
}

#[test]
#[should_panic(expected = "Set-Cookie must match")]
fn login_rejects_a_cookie_without_secure() {
    let doc = openapi();
    let mut login = examples("sessions.json").remove(0);
    let cookie = login.headers["Set-Cookie"].as_str().unwrap().replace("; Secure", "");
    login.headers.insert("Set-Cookie".into(), json!(cookie));
    check_exchange(&doc, &doc["paths"]["/sessions"]["post"], login);
}

#[test]
fn login_advertises_the_documented_operations_and_limits() {
    let doc = openapi();
    let session: Session = serde_json::from_value(examples("sessions.json").remove(0).response).unwrap();
    let operations: BTreeSet<_> = doc["paths"]
        .as_object()
        .unwrap()
        .values()
        .flat_map(path_operations)
        .filter(|(_, op)| op.get("security").is_none())
        .map(|(_, op)| op["operationId"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(session.allowed_operations.into_iter().collect::<BTreeSet<_>>(), operations);
    let parameters = &doc["components"]["parameters"];
    assert_eq!(parameters["Limit"]["schema"]["maximum"], session.max_page_size);
    assert_eq!(parameters["Search"]["schema"]["maxLength"], session.max_search_chars);
    assert_eq!(parameters["Size"]["schema"]["enum"], json!(session.media.thumbnail_sizes));
}
