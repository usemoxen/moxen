"""Composes the painted TUI frames from `shots/readme/` into marketing-grade
README screenshots in `docs/assets/screenshots/`.

usage: python3 -I scripts/compose-readme-shots.py <raw_dir> <dest_dir>
"""
from __future__ import annotations

import base64
import io
import os
import pathlib
import sys

from PIL import Image
from playwright.sync_api import sync_playwright

REPO_ROOT = pathlib.Path(__file__).resolve().parent.parent
BRAND_DIR = REPO_ROOT / "docs" / "assets" / "brand"
MAX_BYTES = 450_000

THEMES = {
    "dark": {
        "shot_dir": "moxen",
        "color_scheme": "dark",
        "wordmark": BRAND_DIR / "wordmark-on-dark.svg",
        "chrome_bg": "#0f0f12",
        "chrome_border": "rgba(255, 255, 255, 0.07)",
        "chrome_title": "#8b8f98",
        "window_border": "rgba(255, 255, 255, 0.13)",
        "window_highlight": "rgba(255, 255, 255, 0.14)",
        "window_shadow": "0 30px 72px rgba(0, 0, 0, 0.62), 0 8px 22px rgba(0, 0, 0, 0.45)",
        "float_border": "rgba(125, 211, 252, 0.24)",
        "float_shadow": "0 38px 90px rgba(0, 0, 0, 0.76), 0 12px 28px rgba(0, 0, 0, 0.55)",
        "tagline_color": "#b7c0ce",
        "bg_hero": (
            "radial-gradient(ellipse 68% 48% at 50% 8%, rgba(77, 116, 168, 0.34), transparent 72%), "
            "radial-gradient(ellipse 36% 24% at 50% 14%, rgba(125, 211, 252, 0.11), transparent 70%), "
            "linear-gradient(155deg, #16181e 0%, #1e2129 48%, #13151a 100%)"
        ),
        "bg_orchestrate": (
            "radial-gradient(ellipse 56% 52% at 74% 18%, rgba(77, 116, 168, 0.30), transparent 70%), "
            "radial-gradient(ellipse 46% 42% at 24% 82%, rgba(196, 181, 253, 0.12), transparent 70%), "
            "linear-gradient(150deg, #15171d 0%, #1d2028 52%, #13151a 100%)"
        ),
        "bg_queue": (
            "radial-gradient(ellipse 52% 48% at 78% 24%, rgba(77, 116, 168, 0.32), transparent 68%), "
            "radial-gradient(ellipse 46% 44% at 26% 74%, rgba(125, 211, 252, 0.14), transparent 68%), "
            "linear-gradient(148deg, #15171d 0%, #1e2128 50%, #121419 100%)"
        ),
        "queue_bg": "#17171b",
    },
    "light": {
        "shot_dir": "catppuccin-latte",
        "color_scheme": "light",
        "wordmark": BRAND_DIR / "wordmark.svg",
        "chrome_bg": "#e6e9ef",
        "chrome_border": "rgba(19, 20, 21, 0.08)",
        "chrome_title": "#6c7086",
        "window_border": "rgba(19, 20, 21, 0.14)",
        "window_highlight": "rgba(255, 255, 255, 0.85)",
        "window_shadow": "0 26px 64px rgba(19, 28, 45, 0.18), 0 6px 18px rgba(19, 28, 45, 0.10)",
        "float_border": "rgba(77, 116, 168, 0.32)",
        "float_shadow": "0 34px 80px rgba(19, 28, 45, 0.28), 0 10px 24px rgba(19, 28, 45, 0.16)",
        "tagline_color": "#444e5e",
        "bg_hero": (
            "radial-gradient(ellipse 68% 48% at 50% 8%, rgba(77, 116, 168, 0.22), transparent 72%), "
            "radial-gradient(ellipse 42% 28% at 50% 16%, rgba(140, 176, 218, 0.18), transparent 70%), "
            "linear-gradient(155deg, #f3f5f9 0%, #e7edf6 52%, #dde5f0 100%)"
        ),
        "bg_orchestrate": (
            "radial-gradient(ellipse 56% 52% at 74% 18%, rgba(77, 116, 168, 0.20), transparent 70%), "
            "radial-gradient(ellipse 46% 42% at 24% 82%, rgba(136, 57, 239, 0.09), transparent 70%), "
            "linear-gradient(150deg, #f4f6fa 0%, #e8eef6 52%, #dfe6f0 100%)"
        ),
        "bg_queue": (
            "radial-gradient(ellipse 52% 48% at 78% 24%, rgba(77, 116, 168, 0.22), transparent 68%), "
            "radial-gradient(ellipse 46% 44% at 26% 74%, rgba(30, 102, 245, 0.10), transparent 68%), "
            "linear-gradient(148deg, #f3f5f9 0%, #e7edf6 50%, #dde5f1 100%)"
        ),
        "queue_bg": "#dce0e8",
    },
}


def img_data_uri(path: pathlib.Path) -> str:
    encoded = base64.b64encode(path.read_bytes()).decode("ascii")
    return f"data:image/png;base64,{encoded}"


def find_chromium_executable() -> str | None:
    candidates = [
        pathlib.Path.home()
        / "Library/Caches/ms-playwright/chromium_headless_shell-1255/chrome-headless-shell-mac-arm64/chrome-headless-shell",
    ]
    for candidate in candidates:
        if candidate.is_file():
            return str(candidate)
    return None


COMMON_CSS = """
* { box-sizing: border-box; margin: 0; padding: 0; }
html, body {
  width: 100%;
  height: 100%;
  overflow: hidden;
  -webkit-font-smoothing: antialiased;
  font-family: -apple-system, BlinkMacSystemFont, "SF Pro Display", "Segoe UI", Roboto, sans-serif;
}
.canvas {
  position: relative;
  width: 100%;
  height: 100%;
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
}
.window {
  position: relative;
  border-radius: 14px;
  overflow: hidden;
  border: 1px solid var(--win-border);
  box-shadow: var(--win-shadow);
  background: var(--chrome-bg);
}
.window::after {
  content: "";
  position: absolute;
  inset: 0;
  border-radius: 14px;
  box-shadow: inset 0 1px 0 var(--win-highlight);
  pointer-events: none;
}
.titlebar {
  height: 36px;
  background: var(--chrome-bg);
  border-bottom: 1px solid var(--chrome-border);
  display: flex;
  align-items: center;
  justify-content: center;
  position: relative;
  padding: 0 14px;
}
.dots {
  position: absolute;
  left: 14px;
  display: flex;
  gap: 8px;
  align-items: center;
}
.dot {
  width: 11px;
  height: 11px;
  border-radius: 50%;
}
.dot.r { background: #ff5f57; }
.dot.y { background: #febc2e; }
.dot.g { background: #28c840; }
.wintitle {
  font-family: "SF Mono", "JetBrains Mono", ui-monospace, Menlo, monospace;
  font-size: 12.5px;
  font-weight: 500;
  color: var(--chrome-title);
  letter-spacing: 0.01em;
}
.screen {
  display: block;
  width: 100%;
  height: auto;
}
"""


def build_hero_html(t: dict, workspace_uri: str) -> str:
    wordmark_svg = t["wordmark"].read_text(encoding="utf-8")
    return f"""<!doctype html>
<html>
<head><meta charset="utf-8"><style>
{COMMON_CSS}
:root {{
  --chrome-bg: {t["chrome_bg"]};
  --chrome-border: {t["chrome_border"]};
  --chrome-title: {t["chrome_title"]};
  --win-border: {t["window_border"]};
  --win-highlight: {t["window_highlight"]};
  --win-shadow: {t["window_shadow"]};
}}
.canvas {{
  /* Transparent: the README page shows through around the window and its shadow. */
  background: transparent;
  justify-content: center;
  padding: 56px;
}}
.brand {{
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 14px;
  margin-bottom: 38px;
}}
.wordmark svg {{
  height: 68px;
  width: auto;
  display: block;
}}
.tagline {{
  font-size: 27px;
  font-weight: 500;
  letter-spacing: -0.018em;
  color: {t["tagline_color"]};
}}
.window {{
  width: 1688px;
}}
</style></head>
<body>
  <div class="canvas">
    <div class="window">
      <div class="titlebar">
        <div class="dots"><span class="dot r"></span><span class="dot y"></span><span class="dot g"></span></div>
        <div class="wintitle">moxen — checkout-api</div>
      </div>
      <img class="screen" src="{workspace_uri}" alt="">
    </div>
  </div>
</body>
</html>"""


def build_orchestrate_html(t: dict, orchestrate_uri: str) -> str:
    return f"""<!doctype html>
<html>
<head><meta charset="utf-8"><style>
{COMMON_CSS}
:root {{
  --chrome-bg: {t["chrome_bg"]};
  --chrome-border: {t["chrome_border"]};
  --chrome-title: {t["chrome_title"]};
  --win-border: {t["window_border"]};
  --win-highlight: {t["window_highlight"]};
  --win-shadow: {t["window_shadow"]};
}}
.canvas {{
  background: {t["bg_orchestrate"]};
  padding: 48px 56px;
}}
.window {{
  width: 1688px;
}}
</style></head>
<body>
  <div class="canvas">
    <div class="window">
      <div class="titlebar">
        <div class="dots"><span class="dot r"></span><span class="dot y"></span><span class="dot g"></span></div>
        <div class="wintitle">moxen — auth-core · Orchestrate</div>
      </div>
      <img class="screen" src="{orchestrate_uri}" alt="">
    </div>
  </div>
</body>
</html>"""


def build_queue_usage_html(t: dict, context_uri: str, queue_uri: str) -> str:
    return f"""<!doctype html>
<html>
<head><meta charset="utf-8"><style>
{COMMON_CSS}
:root {{
  --chrome-bg: {t["chrome_bg"]};
  --chrome-border: {t["chrome_border"]};
  --chrome-title: {t["chrome_title"]};
  --win-border: {t["window_border"]};
  --win-highlight: {t["window_highlight"]};
  --win-shadow: {t["window_shadow"]};
}}
.canvas {{
  background: {t["bg_queue"]};
  display: block;
}}
.back-window {{
  position: absolute;
  top: 44px;
  right: 52px;
  width: 1510px;
}}
.front-window {{
  position: absolute;
  left: 52px;
  bottom: 42px;
  width: 1094px;
  border-color: {t["float_border"]};
  box-shadow: {t["float_shadow"]};
  background: {t["queue_bg"]};
}}
.front-window .titlebar {{
  height: 34px;
  background: {t["queue_bg"]};
}}
.front-window .screen {{
  background: {t["queue_bg"]};
}}
</style></head>
<body>
  <div class="canvas">
    <div class="window back-window">
      <div class="titlebar">
        <div class="dots"><span class="dot r"></span><span class="dot y"></span><span class="dot g"></span></div>
        <div class="wintitle">moxen — checkout-api · Context &amp; Plan Usage</div>
      </div>
      <img class="screen" src="{context_uri}" alt="">
    </div>
    <div class="window front-window">
      <div class="titlebar">
        <div class="dots"><span class="dot r"></span><span class="dot y"></span><span class="dot g"></span></div>
        <div class="wintitle">Work queue · Ctrl+P</div>
      </div>
      <img class="screen" src="{queue_uri}" alt="">
    </div>
  </div>
</body>
</html>"""


def save_optimized_png(png_bytes: bytes, dest: pathlib.Path) -> int:
    """Save crisp PNG under MAX_BYTES. Tries lossless RGB first, then high-palette quantization if needed."""
    img = Image.open(io.BytesIO(png_bytes))
    has_alpha = img.convert("RGBA").getchannel("A").getextrema()[0] < 255
    img = img.convert("RGBA" if has_alpha else "RGB")
    # MEDIANCUT cannot quantize alpha; FASTOCTREE can.
    method = Image.Quantize.FASTOCTREE if has_alpha else Image.Quantize.MEDIANCUT
    buf = io.BytesIO()
    img.save(buf, format="PNG", optimize=True, compress_level=9)
    data = buf.getvalue()
    if len(data) <= MAX_BYTES:
        dest.write_bytes(data)
        return len(data)
    # High-quality 256-color median-cut quantization preserves slate gradients cleanly with sharp text.
    quantized = img.quantize(colors=256, method=method, dither=Image.Dither.FLOYDSTEINBERG)
    buf = io.BytesIO()
    quantized.save(buf, format="PNG", optimize=True, compress_level=9)
    data = buf.getvalue()
    if len(data) > MAX_BYTES:
        quantized = img.quantize(colors=192, method=method, dither=Image.Dither.FLOYDSTEINBERG)
        buf = io.BytesIO()
        quantized.save(buf, format="PNG", optimize=True, compress_level=9)
        data = buf.getvalue()
    dest.write_bytes(data)
    return len(data)


def main() -> None:
    if len(sys.argv) < 3:
        print("usage: compose-readme-shots.py <raw_dir> <dest_dir>", file=sys.stderr)
        sys.exit(2)
    raw_dir = pathlib.Path(sys.argv[1])
    dest_dir = pathlib.Path(sys.argv[2])
    dest_dir.mkdir(parents=True, exist_ok=True)

    executable = find_chromium_executable()
    launch_kwargs = {"executable_path": executable} if executable else {}

    with sync_playwright() as p:
        browser = p.chromium.launch(**launch_kwargs)
        try:
            for mode, spec in THEMES.items():
                if mode != "dark" and "--all" not in sys.argv:
                    continue
                theme_dir = raw_dir / spec["shot_dir"]
                workspace_uri = img_data_uri(theme_dir / "workspace.png")
                orchestrate_uri = img_data_uri(theme_dir / "orchestrate.png")
                context_uri = img_data_uri(theme_dir / "context.png")
                queue_uri = img_data_uri(theme_dir / "queue.png")

                # The README ships one dark screenshot; the other frames and the light theme stay buildable here.
                jobs = [(f"hero-{mode}.png", 1800, 1142, build_hero_html(spec, workspace_uri))]
                if "--all" in sys.argv:
                    jobs += [
                        (f"orchestrate-{mode}.png", 1800, 1134, build_orchestrate_html(spec, orchestrate_uri)),
                        (f"queue-usage-{mode}.png", 1800, 1110, build_queue_usage_html(spec, context_uri, queue_uri)),
                    ]

                for filename, width, height, html in jobs:
                    context = browser.new_context(
                        viewport={"width": width, "height": height},
                        device_scale_factor=1,
                        color_scheme=spec["color_scheme"],
                    )
                    page = context.new_page()
                    page.set_content(html, wait_until="load")
                    raw_png = page.screenshot(type="png", omit_background=filename.startswith("hero-"))
                    context.close()
                    out_path = dest_dir / filename
                    size = save_optimized_png(raw_png, out_path)
                    print(f"wrote {out_path} ({width}x{height}, {size / 1024:.1f} KB)")
        finally:
            browser.close()


if __name__ == "__main__":
    main()
