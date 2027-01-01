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

fn openapi() -> Value {
    serde_json::from_slice(&fs::read(format!("{DOCS}/openapi.json")).unwrap()).unwrap()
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
    let reference = &content["application/json"]["schema"]["$ref"];
    let Some(name) = reference.as_str() else {
        assert!(content["application/json"].is_null() && body.is_null());
        return;
    };
    conforms(doc, &content["application/json"]["schema"], body, name);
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
fn check_scalar(schema: &Value, value: &Value) {
    match schema["$ref"].as_str() {
        Some("#/components/schemas/Kind") => return round_trip::<Kind>(value),
        Some("#/components/schemas/Stars") => return round_trip::<Stars>(value),
        _ => {}
    }
    match schema["type"].as_str().unwrap() {
        "integer" => {
            let n = value.as_u64().unwrap();
            assert!(n >= schema["minimum"].as_u64().unwrap_or(0));
            assert!(n <= schema["maximum"].as_u64().unwrap_or(u64::MAX));
        }
        "string" => {
            let text = value.as_str().unwrap();
            let n = text.chars().count();
            assert!(n >= schema["minLength"].as_u64().unwrap_or(0) as usize);
            assert!(n <= schema["maxLength"].as_u64().unwrap_or(u64::MAX) as usize);
            if let Some(pattern) = schema["pattern"].as_str() {
                assert!(regex::Regex::new(pattern).unwrap().is_match(text), "{text} must match {pattern}");
            }
        }
        "boolean" => assert!(value.is_boolean()),
        other => panic!("unexpected scalar {other}"),
    }
    if let Some(choices) = schema["enum"].as_array() {
        assert!(choices.contains(value));
    }
    if !schema["const"].is_null() {
        assert_eq!(value, &schema["const"]);
    }
}

fn check_exchange(doc: &Value, operation: &Value, mut example: Exchange) {
    for reference in operation["parameters"].as_array().into_iter().flatten() {
        let parameter = resolve(doc, reference);
        let name = parameter["name"].as_str().unwrap();
        if let Some(value) = example.parameters.remove(name) {
            if example.status == 400 && name == "limit" {
                assert!(value.as_u64().unwrap() > parameter["schema"]["maximum"].as_u64().unwrap());
            } else {
                check_scalar(&parameter["schema"], &value);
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
        let error: ApiError = serde_json::from_value(example.response).unwrap();
        assert_eq!(example.status, status(error.code));
    } else if example.status != 204 && example.response.is_null() {
        let mime = example.headers.remove("Content-Type").unwrap();
        assert_eq!(response["content"][mime.as_str().unwrap()]["schema"]["format"], "binary");
    }
    if let Some(headers) = response["headers"].as_object() {
        for (name, reference) in headers {
            let header = resolve(doc, reference);
            assert_eq!(header["required"], true);
            check_scalar(&header["schema"], &example.headers.remove(name).unwrap());
        }
    }
    assert!(example.headers.is_empty(), "unexpected headers {:?}", example.headers);
}

fn status(code: ErrorCode) -> u16 {
    match code {
        ErrorCode::Invalid => 400,
        ErrorCode::Unauthenticated => 401,
        ErrorCode::Unavailable => 404,
        ErrorCode::Stale => 409,
        ErrorCode::UpgradeRequired => 410,
        ErrorCode::Conflict => 412,
        ErrorCode::RangeNotSatisfiable => 416,
        ErrorCode::Unsupported => 422,
        ErrorCode::RateLimited => 429,
        ErrorCode::Busy => 503,
    }
}

#[test]
fn every_example_round_trips_and_covers_the_contract() {
    let doc = openapi();
    assert_eq!(doc["security"], json!([{"session": []}]));
    let mut missing = BTreeSet::new();
    let mut errors = BTreeSet::new();
    for (path, methods) in doc["paths"].as_object().unwrap() {
        for (method, operation) in methods.as_object().unwrap() {
            let name = format!("{} {path}", method.to_uppercase());
            assert_eq!(operation.get("security"), (name == "POST /session").then_some(&json!([])));
            for status in operation["responses"].as_object().unwrap().keys() {
                if status.starts_with('2') {
                    missing.insert((name.clone(), status.parse::<u16>().unwrap()));
                } else {
                    errors.insert(status.parse::<u16>().unwrap());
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
            check_exchange(&doc, operation, example);
        }
    }
    assert!(missing.is_empty(), "missing success examples {missing:?}");
    assert!(errors.is_empty(), "missing error examples {errors:?}");
}

#[test]
fn login_advertises_the_documented_operations_and_limits() {
    let doc = openapi();
    let session: Session = serde_json::from_value(examples("sessions.json").remove(0).response).unwrap();
    let operations: BTreeSet<_> = doc["paths"]
        .as_object()
        .unwrap()
        .values()
        .flat_map(|methods| methods.as_object().unwrap().values())
        .filter(|op| op.get("security").is_none())
        .map(|op| op["operationId"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(session.allowed_operations.into_iter().collect::<BTreeSet<_>>(), operations);
    let parameters = &doc["components"]["parameters"];
    assert_eq!(parameters["Limit"]["schema"]["maximum"], session.max_page_size);
    assert_eq!(parameters["Search"]["schema"]["maxLength"], session.max_search_chars);
    assert_eq!(parameters["Size"]["schema"]["enum"], json!(session.media.thumbnail_sizes));
}
