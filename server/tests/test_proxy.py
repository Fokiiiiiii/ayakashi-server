import importlib.util
import unittest
from pathlib import Path
from types import SimpleNamespace

path = Path(__file__).resolve().parents[1] / "tools/local_proxy.py"
spec = importlib.util.spec_from_file_location("local_proxy", path)
proxy = importlib.util.module_from_spec(spec)
spec.loader.exec_module(proxy)


class ProxyPolicyTest(unittest.TestCase):
    def flow(self, host, path):
        return SimpleNamespace(request=SimpleNamespace(host=host, path=path, port=443, scheme="https", headers={}), response=None)

    def test_game_api_is_forwarded_to_local_gateway(self):
        flow = self.flow("game.ayarabu.com", "/api/GameStartup")
        proxy.request(flow)
        self.assertEqual((flow.request.scheme, flow.request.host, flow.request.port), ("http", "127.0.0.1", 18081))
        self.assertIsNone(flow.response)

    def test_dmm_payment_callback_is_forwarded_to_local_gateway(self):
        flow = self.flow("game.ayarabu.com", "/dmm/DmmAndroidPaymentCallBack?order=1")
        proxy.request(flow)
        self.assertEqual((flow.request.host, flow.request.port), ("127.0.0.1", 18081))
        self.assertEqual(flow.request.headers["x-local-original-host"], "game.ayarabu.com")
        self.assertIsNone(flow.response)

        for path in ("/dmm/DmmAndroidPaymentCallBack/extra", "/dmm/DmmAndroidPaymentCallBackExtra"):
            flow = self.flow("game.ayarabu.com", path)
            proxy.request(flow)
            self.assertEqual(flow.response.status_code, 204)

    def test_only_asset_bundles_are_allowed_to_leave(self):
        asset = self.flow("game.ayarabu.com", "/AssetBundles/DmmAndroid/example")
        proxy.request(asset)
        self.assertIsNone(asset.response)
        sdk = self.flow("api.store.games.dmm.com", "/maintenance")
        proxy.request(sdk)
        self.assertEqual(sdk.request.host, "127.0.0.1")
        self.assertEqual(sdk.request.headers["x-local-original-host"], "api.store.games.dmm.com")
        for host, path in (("game.ayarabu.com", "/other"), ("example.com", "/AssetBundles/")):
            flow = self.flow(host, path)
            proxy.request(flow)
            self.assertEqual(flow.response.status_code, 204)


if __name__ == "__main__":
    unittest.main()
