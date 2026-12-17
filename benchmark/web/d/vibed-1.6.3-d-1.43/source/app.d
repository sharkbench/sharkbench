import vibe.core.core : runApplication;
import vibe.http.client : connectHTTP, HTTPMethod;
import vibe.http.router;
import vibe.http.server;
import vibe.stream.operations : readAllUTF8;
import djson;

// Fetches the data source JSON and returns the serialized entry for `symbol`.
private string fetchEntry(string path, string symbol)
{
    string entry;

    auto cli = connectHTTP("127.0.0.1", 5002);
    cli.request(
        (scope creq) {
            creq.method = HTTPMethod.GET;
            creq.requestURL = path;
        },
        (scope cres) {
            auto body = cres.bodyReader.readAllUTF8();
            body.walkJSON!("$.*", (JValue v, const(PathItem)[] p) {
                if (p[0].key != symbol) return WalkControl.next;
                entry = v.toJSON();
                return WalkControl.stop;
            });
        }
    );
    return entry;
}

void elementHandler(scope HTTPServerRequest req, scope HTTPServerResponse res)
{
    auto symbol = req.query.get("symbol");
    auto entry = fetchEntry("/element.json", symbol);
    if (entry is null) {
        res.statusCode = HTTPStatus.notFound;
        res.writeBody("Not Found");
        return;
    }
    res.writeBody(entry, "application/json");
}

void shellsHandler(scope HTTPServerRequest req, scope HTTPServerResponse res)
{
    auto symbol = req.query.get("symbol");
    auto entry = fetchEntry("/shells.json", symbol);
    if (entry is null) {
        res.statusCode = HTTPStatus.notFound;
        res.writeBody("Not Found");
        return;
    }
    res.writeBody(`{"shells":` ~ entry ~ `}`, "application/json");
}

void main()
{
    auto router = new URLRouter;
    router.get("/api/v1/periodic-table/element", &elementHandler);
    router.get("/api/v1/periodic-table/shells", &shellsHandler);

    auto settings = new HTTPServerSettings;
    settings.options |= HTTPServerOption.reusePort;
    settings.port = 5001;
    settings.bindAddresses = ["0.0.0.0"];
    settings.serverString = "";

    listenHTTP(settings, router);
    runApplication();
}
