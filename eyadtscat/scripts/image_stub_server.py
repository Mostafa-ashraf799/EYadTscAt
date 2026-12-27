"""colibri's real image API server in front of its stub engine (no model).

The stub draws a synthetic picture from (prompt, seed, size). It checks the
whole network path, not image quality.
  python3 image_stub_server.py ENGINES_C_DIR PORT"""
import sys
import tempfile
from pathlib import Path

engines, port = Path(sys.argv[1]).resolve(), int(sys.argv[2])
sys.path[:0] = [str(engines), str(engines / "tests")]
from qwen_image_fixture import STUB, make_fake_pipeline, stub_env  # noqa: E402

import image_engine  # noqa: E402
from openai_server import APIServer  # noqa: E402

with tempfile.TemporaryDirectory() as tmp:
    model = make_fake_pipeline(Path(tmp) / "model")
    engine = image_engine.ImageEngine(STUB, model, env=stub_env(0.05), on_log=lambda _m: None)
    server = APIServer(("127.0.0.1", port), engine, "stub-image", None, 16, max_queue=8,
                       queue_timeout=60)
    print("listening on", port, flush=True)
    server.serve_forever()
