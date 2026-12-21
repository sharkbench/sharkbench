use crate::benchmark::benchmark::{run_benchmark, AdditionalData, IterationResult};
use crate::benchmark::runner::RunConfig;
use crate::benchmark::task::WebTask;
use crate::utils::copy_files;
use crate::utils::docker_runner::StartMode;
use crate::utils::docker_stats::DockerStatsReader;
use crate::utils::http_load_tester::{
    run_http_load_test, PendingValidationResponse, PreparedHttpRequest,
};
use crate::utils::result_writer::write_result_to_file;
use crate::utils::serialization::SerializedValue;
use crate::utils::version_migrator::VersionMigrator;
use crate::utils::work_dir;
use indexmap::IndexMap;
use reqwest::StatusCode;
use serde::Deserialize;
use std::collections::HashMap;
use std::fs;
use std::time::Duration;

/// The benchmark and the web data source both run with host networking, so every request
/// goes through loopback without docker-proxy, Docker bridge, NAT or DNS lookups.
/// The benchmark listens on port 5001 and the web data source on port 5002.
const COMPOSE_FILE: &str = r#"
services:
  benchmark:
    build: .
    container_name: benchmark
    network_mode: host
    deploy:
      resources:
        limits:
          cpus: "1.0"
"#;

const BENCHMARK_PORT: u16 = 5001;
const BENCHMARK_URL: &str = "http://127.0.0.1:5001";
const DATA_SOURCE_RESET_URL: &str = "http://127.0.0.1:5002/reset";
const DATA_SOURCE_MODE_URL: &str = "http://127.0.0.1:5002/mode";
const DATA_SOURCE_DOCUMENT_URLS: [&str; 2] = [
    "http://127.0.0.1:5002/element.json",
    "http://127.0.0.1:5002/shells.json",
];

const DEFAULT_CONCURRENCY: usize = 32;

pub fn benchmark_web(
    task: &WebTask,
    requests: &WebRequests,
    stats_reader: &mut DockerStatsReader,
    config: &RunConfig,
) {
    let meta_data = &task.meta_data;
    let language_version = &task.language_version;
    let framework_version = &task.framework_version;

    let concurrency = match meta_data.concurrency {
        Some(concurrency) => {
            println!(
                " -> Using concurrency = {} instead of default = {}",
                concurrency, DEFAULT_CONCURRENCY
            );
            concurrency
        }
        None => DEFAULT_CONCURRENCY,
    };

    let src_dir = task.dir.path.as_str();
    let dir = work_dir::prepare_work_dir(src_dir);

    if let Some(copy_files) = &meta_data.copy {
        copy_files::copy_files(src_dir, dir, &copy_files);
    }

    let mut version_migrations = Vec::with_capacity(2);

    if meta_data.language_version.len() > 1 {
        version_migrations.push(VersionMigrator::new(
            dir,
            meta_data.language_version_regex.clone(),
            meta_data.language_version[0].clone(),
            language_version.clone(),
        ));
    }

    if meta_data.framework_version.len() > 1 {
        // Also migrate the framework version
        version_migrations.push(VersionMigrator::new(
            dir,
            meta_data.framework_version_regex.clone(),
            meta_data.framework_version[0].clone(),
            framework_version.clone(),
        ));
    }

    #[rustfmt::skip]
    let result = run_benchmark(
        dir,
        COMPOSE_FILE,
        stats_reader,
        &version_migrations,
        match config.validate {
            true => 0,
            false => match meta_data.extended_warmup {
                true => 5,
                false => 1,
            },
        },
        match config.validate {
            true => 1,
            false => 5,
        },
        StartMode::Detached { ready_port: Some(BENCHMARK_PORT) },
        |_| {
            let _ = reqwest::blocking::get(DATA_SOURCE_RESET_URL).expect("Failed to reset counter");

            let result = run_http_load_test(
                concurrency,
                Duration::from_secs(match config.validate {
                    true => 2,
                    false => 15,
                }),
                &requests.load,
                response_validator,
                config.verbose,
            );

            if let Ok(response) = reqwest::blocking::get(DATA_SOURCE_RESET_URL) {
                let data_source_counter = response.text().expect("Failed to read counter").parse::<i32>().expect("Failed to parse counter");
                if data_source_counter < result.success_count {
                    // Note: data_source_counter might be bigger when some requests are timed out, which is fine
                    panic!("Request count measured by data source: {}.
Successful responses by framework: {}.
Maybe some requests were not fired but cached responses were used?",
                        data_source_counter, result.success_count);
                }
            } else {
                panic!("Failed to reset counter");
            }

            let mut additional_data: IndexMap<String, AdditionalData> = IndexMap::new();
            additional_data.insert("rps_median".to_string(), AdditionalData::Int(result.rps_median));
            additional_data.insert("rps_p99".to_string(), AdditionalData::Int(result.rps_p99));
            additional_data.insert("latency_median".to_string(), AdditionalData::Int(result.latency_median.as_micros() as i32));
            additional_data.insert("latency_p99".to_string(), AdditionalData::Int(result.latency_p99.as_micros() as i32));
            additional_data.insert("errors".to_string(), AdditionalData::Int(result.fail_count));

            let mut debugging_data: IndexMap<String, AdditionalData> = IndexMap::new();
            debugging_data.insert("success".to_string(), AdditionalData::Int(result.success_count));
            debugging_data.insert("time".to_string(), AdditionalData::Int(result.total_time.as_millis() as i32));

            Ok(IterationResult {
                additional_data,
                debugging_data,
            })
        },
        || verify_full_parse(requests),
    );

    work_dir::remove_work_dir();

    if config.validate {
        return;
    }

    #[rustfmt::skip]
    write_result_to_file(
        "result/web_result.csv",
        &Vec::from([
            ("language", meta_data.language.as_str()),
            ("mode", meta_data.mode.as_str()),
            ("version", language_version.as_str()),
            ("framework", meta_data.framework.as_str()),
            ("framework_stdlib", meta_data.framework_stdlib.to_string().as_str()),
            ("framework_website", meta_data.framework_website.as_str()),
            ("framework_flavor", meta_data.framework_flavor.as_str()),
            ("framework_version", framework_version.as_str()),
            ("concurrency", concurrency.to_string().as_str()),
            ("path", task.dir.result_path().as_str()),
        ]),
        &Vec::from([
            ("rps_median", result.additional_data.get("rps_median").unwrap().to_string().as_str()),
            ("rps_p99", result.additional_data.get("rps_p99").unwrap().to_string().as_str()),
            ("latency_median", result.additional_data.get("latency_median").unwrap().to_string().as_str()),
            ("latency_p99", result.additional_data.get("latency_p99").unwrap().to_string().as_str()),
            ("memory_median", result.memory_median.to_string().as_str()),
            ("memory_p99", result.memory_p99.to_string().as_str()),
            ("errors", result.additional_data.get("errors").unwrap().to_string().as_str()),
            ("build_time", result.build_time.to_string().as_str()),
        ]),
        take_bigger_rps,
    )
    .expect("Failed to write result to file");
}

/// The requests sent to every web benchmark together with the expected responses.
pub struct WebRequests {
    /// The requests of the load test.
    load: Vec<PreparedHttpRequest>,

    /// The requests for the first entry of the data source documents.
    first_entry: Vec<PreparedHttpRequest>,

    /// The requests for the last entry of the data source documents.
    last_entry: Vec<PreparedHttpRequest>,
}

pub fn prepare_requests() -> WebRequests {
    let data = load_data();
    let (first_symbol, first_element) = data.first().unwrap();
    let (last_symbol, last_element) = data.last().unwrap();

    WebRequests {
        load: [
            data.iter()
                .map(|(k, v)| element_request(k, v))
                .collect::<Vec<PreparedHttpRequest>>(),
            data.iter()
                .map(|(k, v)| shells_request(k, v))
                .collect::<Vec<PreparedHttpRequest>>(),
        ]
        .concat(),
        first_entry: vec![
            element_request(first_symbol, first_element),
            shells_request(first_symbol, first_element),
        ],
        last_entry: vec![
            element_request(last_symbol, last_element),
            shells_request(last_symbol, last_element),
        ],
    }
}

fn element_request(symbol: &str, element: &PeriodicTableElement) -> PreparedHttpRequest {
    PreparedHttpRequest {
        url: format!(
            "{}/api/v1/periodic-table/element?symbol={}",
            BENCHMARK_URL, symbol
        ),
        expected_response: HashMap::from([
            (
                "name".to_string(),
                SerializedValue::StringValue(element.name.to_string()),
            ),
            (
                "number".to_string(),
                SerializedValue::IntValue(element.number as i32),
            ),
            (
                "group".to_string(),
                SerializedValue::IntValue(element.group as i32),
            ),
        ]),
    }
}

fn shells_request(symbol: &str, element: &PeriodicTableElement) -> PreparedHttpRequest {
    PreparedHttpRequest {
        url: format!(
            "{}/api/v1/periodic-table/shells?symbol={}",
            BENCHMARK_URL, symbol
        ),
        expected_response: HashMap::from([(
            "shells".to_string(),
            SerializedValue::IntListValue(
                element
                    .shells
                    .iter()
                    .map(|v| *v as i32)
                    .collect::<Vec<i32>>(),
            ),
        )]),
    }
}

#[derive(Deserialize)]
struct PeriodicTableElement {
    name: String,
    number: u8,
    group: u8,
    shells: Vec<u8>,
}

/// Returns the elements in the order of the data source documents.
fn load_data() -> IndexMap<String, PeriodicTableElement> {
    let data: String = fs::read_to_string("src/benchmark/web/data/static/data.json").unwrap();
    serde_json::from_str(data.as_str()).unwrap()
}

/// Panics if the benchmark does not parse the whole data source document on every request.
///
/// The data source serves documents with a syntax error away from the requested entry.
/// A benchmark that parses the document cannot answer these requests.
/// A benchmark that only scans the text for the requested entry still answers them correctly.
fn verify_full_parse(requests: &WebRequests) {
    println!(" -> Checking that the data source documents are fully parsed");

    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(5))
        .build()
        .unwrap();

    let probes = [
        ("corrupt-head", "before", &requests.last_entry),
        ("corrupt-tail", "after", &requests.first_entry),
    ];

    let mut violations: Vec<String> = Vec::new();
    for (mode, error_position, probe_requests) in probes {
        set_data_source_mode(mode);
        for request in probe_requests {
            // Anything but the correct response is fine: an error status, a closed connection, ...
            let Ok(response) = client.get(&request.url).send() else {
                continue;
            };
            if response.status() != StatusCode::OK {
                continue;
            }
            let Ok(body) = response.text() else {
                continue;
            };
            let response = PendingValidationResponse {
                url: &request.url,
                body,
                expected_body: &request.expected_response,
            };
            if response_validator(&response).is_ok() {
                violations.push(format!(
                    " - {} (syntax error {} the requested entry)",
                    request.url, error_position
                ));
            }
        }
    }

    set_data_source_mode("valid");

    if !violations.is_empty() {
        panic!(
            "Answered correctly although the data source document is invalid JSON:
{}
The data source document must be fully parsed on every request.",
            violations.join("\n")
        );
    }
}

/// Selects the document variant served by the data source: `valid`, `corrupt-head` or `corrupt-tail`.
/// Panics if the data source does not serve it afterwards, as the check would pass every benchmark.
fn set_data_source_mode(mode: &str) {
    reqwest::blocking::get(format!("{}/{}", DATA_SOURCE_MODE_URL, mode))
        .expect("Failed to set data source mode");

    for url in DATA_SOURCE_DOCUMENT_URLS {
        let document = reqwest::blocking::get(url)
            .and_then(|response| response.text())
            .expect("Failed to read data source document");
        let valid = serde_json::from_str::<serde_json::Value>(&document).is_ok();
        if valid != (mode == "valid") {
            panic!("Data source mode is {mode}, but {url} is valid: {valid}");
        }
    }
}

fn response_validator(response: &PendingValidationResponse) -> Result<(), String> {
    let json: serde_json::Value = {
        match serde_json::from_str::<serde_json::Value>(&response.body) {
            Ok(json) => json,
            Err(_) => return Err(format!("Failed to parse JSON: {}", &response.body)),
        }
    };

    for (key, expected_value) in response.expected_body {
        let actual_value = json.get(key).ok_or(&format!(
            r#"Expected "{key}": {expected_value} but this key does not exist"#,
        ))?;
        match expected_value {
            SerializedValue::StringValue(v) => {
                if actual_value.as_str().ok_or(&format!(
                    r#"Expected "{key}": {expected_value} but got <{actual_value:?}>"#,
                ))? != v
                {
                    return Err(format!(
                        r#"Expected "{key}": {expected_value} but got <{actual_value:?}>"#,
                    ));
                }
            }
            SerializedValue::IntValue(v) => {
                if actual_value.as_i64().ok_or(&format!(
                    r#"Expected "{key}": {expected_value} but got <{actual_value:?}>"#,
                ))? != *v as i64
                {
                    return Err(format!(
                        r#"Expected "{key}": {expected_value} but got <{actual_value:?}>"#,
                    ));
                }
            }
            SerializedValue::IntListValue(v) => {
                let actual_list = actual_value.as_array().ok_or(&format!(
                    r#"Expected "{key}": {expected_value} but got <{actual_value:?}>"#,
                ))?;
                if actual_list.len() != v.len() {
                    return Err(format!(
                        r#"Expected "{key}": {expected_value} but got <{actual_value:?}>"#,
                    ));
                }
                for (i, actual_value) in actual_list.iter().enumerate() {
                    if actual_value.as_i64().ok_or(&format!(
                        r#"Expected "{key}": {expected_value} but got <{actual_value:?}>"#,
                    ))? != v[i] as i64
                    {
                        return Err(format!(
                            r#"Expected "{key}": {expected_value} but got <{actual_value:?}>"#,
                        ));
                    }
                }
            }
        }
    }

    Ok(())
}

fn take_bigger_rps<'a>(old_values: &'a [&'a str], new_values: &'a [&'a str]) -> &'a [&'a str] {
    if old_values[0].parse::<i32>().unwrap() > new_values[0].parse::<i32>().unwrap() {
        println!(
            " -> Keeping old values (rps_median: {} > {})",
            old_values[0], new_values[0]
        );
        old_values
    } else {
        new_values
    }
}
