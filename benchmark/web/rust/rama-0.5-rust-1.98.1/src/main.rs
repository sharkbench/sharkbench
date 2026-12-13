use rama::{
    Layer, Service,
    error::{BoxError, ErrorExt, extra::OpaqueError},
    graceful::WeakScope,
    http::{
        Body, BodyExtractExt, Request, Response, StatusCode,
        body::OptionalBody,
        client::EasyHttpWebClient,
        layer::{
            error_handling::ErrorHandlerLayer, map_response_body::MapResponseBodyLayer,
            required_header::AddRequiredRequestHeadersLayer, timeout::TimeoutLayer,
        },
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
    layer::MapErrLayer,
    net::address::SocketAddress,
    service::BoxService,
};
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, sync::Arc, time::Duration};

#[cfg(feature = "tracing")]
use ::{
    rama::http::layer::trace::TraceLayer,
    rama::telemetry::tracing::{
        self,
        level_filters::LevelFilter,
        subscriber::{EnvFilter, fmt, layer::SubscriberExt as _, util::SubscriberInitExt},
    },
};

type Client = Arc<BoxService<Request, Response<OptionalBody<Body>>, OpaqueError>>;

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

    let app = Router::new_with_state(new_client())
        .with_get("/api/v1/periodic-table/element", get_element)
        .with_get("/api/v1/periodic-table/shells", get_shells);

    let addr = SocketAddress::default_ipv4(5001);

    #[cfg(feature = "tracing")]
    let http_service = {
        tracing::info!("run benchmark rama server @ {addr}");
        Arc::new((TraceLayer::new_for_http(), ErrorHandlerLayer::new()).into_layer(app))
    };

    #[cfg(not(feature = "tracing"))]
    let http_service = Arc::new(ErrorHandlerLayer::new().into_layer(app));

    HttpServer::new_http1(WeakScope::detached())
        .listen(addr, http_service)
        .await
}

#[derive(Deserialize)]
struct SymbolQuery {
    symbol: String,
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
        .send()
        .await
        .map_err(internal_error)?
        .error_for_status()
        .map_err(internal_error)?;
    let mut data: HashMap<String, T> = response.try_into_json().await.map_err(internal_error)?;
    data.remove(symbol)
        .ok_or_else(|| StatusCode::NOT_FOUND.into())
}

fn internal_error(_err: impl std::fmt::Debug) -> StatusCode {
    #[cfg(feature = "tracing")]
    tracing::error!(err = ?_err, "data source request failed");
    StatusCode::INTERNAL_SERVER_ERROR
}

fn new_client() -> Client {
    let http_client = EasyHttpWebClient::connector_builder(WeakScope::detached())
        .with_default_tcp_connector()
        .with_default_dns_connector()
        .without_proxy_support()
        .without_tls_support()
        .with_default_http_connector()
        .with_default_connection_pool()
        .build_client();

    Arc::new(
        (
            MapErrLayer::new(ErrorExt::into_opaque_error),
            TimeoutLayer::new(Duration::from_secs(10)),
            AddRequiredRequestHeadersLayer::new(),
            MapResponseBodyLayer::new(Body::new),
        )
            .into_layer(http_client)
            .boxed(),
    )
}

#[derive(Deserialize, Serialize)]
struct Element {
    name: String,
    number: u8,
    group: u8,
}

#[derive(Serialize)]
struct ShellsResponse {
    shells: Vec<u8>,
}
