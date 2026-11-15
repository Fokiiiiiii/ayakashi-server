from mitmproxy import http


def request(flow: http.HTTPFlow) -> None:
    host = flow.request.host
    path = flow.request.path.split("?", 1)[0]
    if host == "game.ayarabu.com" and path.startswith("/AssetBundles/"):
        return
    if (host == "game.ayarabu.com" and (
        path == "/dmm/DmmAndroidPaymentCallBack" or path.startswith("/api/")
    )) or host in {
        "www.dmm.co.jp", "api.store.games.dmm.com", "gw.dmmapis.com", "osapi.dmm.com"
    }:
        flow.request.headers["x-local-original-host"] = host
        flow.request.scheme = "http"
        flow.request.host = "127.0.0.1"
        flow.request.port = 18081
    else:
        flow.response = http.Response.make(204, b"")
