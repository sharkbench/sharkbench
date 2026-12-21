import std.datetime;
import djson;
import serverino;
import requests : req = Request;

mixin ServerinoMain;

// With a single CPU, parallel GC marking threads only compete with the worker
extern(C) __gshared string[] rt_options = ["gcopt=parallel:0"];

__gshared req client = req();

@onServerInit ServerinoConfig configure()
{
	return ServerinoConfig
		.create()
        .setHttpTimeout(15.seconds)
        .enableKeepAlive(100.seconds)
   		.addListener("0.0.0.0", 5001)
        .setDaemonInstances(1)
        .setWorkers(1)
        .enableWorkerBacklog(8);
}

// Parses the whole document into a tree and returns the serialized member named `symbol`
string findEntry(string json, string symbol) {
    auto entry = parseJSONComplete(json).getPtr(symbol);
    if (entry is null) throw new Exception("Unknown symbol: " ~ symbol);
    return entry.toJSON();
}

@endpoint
@route!("/api/v1/periodic-table/element") void elementHandler(Request req, Output output) {
    auto symbol = req.get.read("symbol");
    auto rs = client.get("http://127.0.0.1:5002/element.json");
    auto entry = findEntry((rs.responseBody).toString(), symbol);

    output.addHeader("content-type", "application/json");
    output ~= entry;
}

@endpoint
@route!("/api/v1/periodic-table/shells") void shellsHandler(Request req, Output output) {
    auto symbol = req.get.read("symbol");
    auto rs = client.get("http://127.0.0.1:5002/shells.json");
    auto entry = findEntry((rs.responseBody).toString(), symbol);

    output.addHeader("content-type", "application/json");
    output ~= `{"shells": ` ~ entry ~ `}`;
}
