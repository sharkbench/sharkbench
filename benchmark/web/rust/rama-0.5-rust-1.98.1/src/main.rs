use rama::{
    error::BoxError,
    graceful::WeakScope,
    http::{
        BodyExtractExt, StatusCode,
        client::DefaultHttpWebClient,
        layer::{error_handling::ErrorHandler, required_header::AddRequiredRequestHeaders},
        server::HttpServer,
        service::{
            client::HttpClientExt,
            web::{
                Router,
                extract::{Query, State},
                response::{Json, Result},
            },
        },
    },
    net::address::SocketAddress,
    utils::{collections::smallvec::SmallVec, str::smol_str::SmolStr},
};
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, sync::Arc, time::Duration};

#[cfg(feature = "tracing")]
use ::{
    rama::http::layer::trace::Trace,
    rama::telemetry::tracing::{
        self,
        level_filters::LevelFilter,
        subscriber::{EnvFilter, fmt, layer::SubscriberExt as _, util::SubscriberInitExt},
    },
};

type Client = AddRequiredRequestHeaders<DefaultHttpWebClient>;

#[tokio::main]
async fn main() -> Result<(), BoxError> {
    #[cfg(feature = "tracing")]
    let _ = tracing::subscriber::registry()
        .with(fmt::layer())
        .with(
            EnvFilter::builder()
                .with_default_directive(LevelFilter::INFO.into())
                .from_env_lossy(),
        )
        .try_init();

    let client = AddRequiredRequestHeaders::new(DefaultHttpWebClient::default());
    let app = Router::new_with_state(client)
        .with_get("/api/v1/periodic-table/element", get_element)
        .with_get("/api/v1/periodic-table/shells", get_shells);

    let addr = SocketAddress::default_ipv4(5001);

    let app = ErrorHandler::new(app);
    #[cfg(feature = "tracing")]
    let app = Trace::new_for_http(app);

    HttpServer::new_http1(WeakScope::detached())
        .listen(addr, Arc::new(app))
        .await
}

#[derive(Deserialize)]
struct SymbolQuery {
    symbol: SmolStr,
}

async fn get_element(
    Query(query): Query<SymbolQuery>,
    State(client): State<Client>,
) -> Result<Json<Element>> {
    fetch_symbol(&client, "http://127.0.0.1:5002/element.json", &query.symbol)
        .await
        .map(Json)
}

async fn get_shells(
    Query(query): Query<SymbolQuery>,
    State(client): State<Client>,
) -> Result<Json<ShellsResponse>> {
    let shells = fetch_symbol(&client, "http://127.0.0.1:5002/shells.json", &query.symbol).await?;
    Ok(Json(ShellsResponse { shells }))
}

async fn fetch_symbol<T: serde::de::DeserializeOwned + Send + 'static>(
    client: &Client,
    uri: &str,
    symbol: &str,
) -> Result<T> {
    let response = client
        .get(uri)
        .send_with_timeout(Duration::from_secs(10))
        .await
        .map_err(internal_error)?
        .error_for_status()
        .map_err(internal_error)?;
    let mut data: HashMap<SmolStr, T> = response.try_into_json().await.map_err(internal_error)?;
    data.remove(symbol)
        .ok_or_else(|| StatusCode::NOT_FOUND.into())
}

fn internal_error(_err: impl std::fmt::Debug) -> StatusCode {
    #[cfg(feature = "tracing")]
    tracing::error!(err = ?_err, "data source request failed");
    StatusCode::INTERNAL_SERVER_ERROR
}

#[derive(Deserialize, Serialize)]
struct Element {
    name: SmolStr,
    number: u8,
    group: u8,
}

#[derive(Serialize)]
struct ShellsResponse {
    shells: SmallVec<[u8; 8]>,
}
