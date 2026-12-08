#!/usr/bin/env python3
"""Build windows/crates/shared/src/english_supplement.txt from pinned permissive sources.

Sources:
1. ZeroCon curated technical/modern/JP-ecosystem vocabulary (project-owned).
2. streetsidesoftware/cspell-dicts (MIT License, pinned commit).
3. WorksApplications/SudachiDict Full 20260723 (Apache License 2.0, small_lex + core_lex).

wordfreq 3.1.1 (large_en.msgpack.gz) is used strictly at build time as an overlap
filter so common lowercase words already present in the device-downloaded 30,000-word
base are not duplicated unless they carry a curated/CamelCase canonical casing.
Zero wordfreq entries are copied into the generated file.
"""

from __future__ import annotations

import argparse
import gzip
import io
import os
import re
import urllib.request
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
DEFAULT_OUTPUT = ROOT / "windows" / "crates" / "shared" / "src" / "english_supplement.txt"
USER_AGENT = "ZeroConvert-IME dictionary builder (https://github.com/g0083/ZeroConvert-IME)"

CSPELL_COMMIT = "821ce032b5a8b44b29c9b6afc09280de3e46dba4"
SUDACHI_VERSION = "20260723"
WORDFREQ_COMMIT = "ec48c0a1237f271b343fa4e38fb896c8da587804"

# Verified MIT-licensed dictionaries from streetsidesoftware/cspell-dicts.
CSPELL_SOURCES: list[tuple[str, str]] = [
    ("software-terms", "dict/softwareTerms.txt"),
    ("software-terms", "dict/computing-acronyms.txt"),
    ("software-terms", "dict/webServices.txt"),
    ("software-terms", "dict/networkingTerms.txt"),
    ("companies", "dict/companies.txt"),
    ("fullstack", "dict/fullstack.txt"),
    ("aws", "dict/aws.txt"),
    ("docker", "src/docker-words.txt"),
    ("k8s", "dict/k8s.txt"),
    ("git", "src/terms.txt"),
    ("npm", "dict/npm.txt"),
    ("rust", "src/rust.txt"),
    ("swift", "src/swift.txt"),
    ("sql", "src/common-terms.txt"),
    ("redis", "dict/redis.txt"),
    ("css", "dict/css.txt"),
    ("terraform", "dict/terraform.txt"),
    ("data-science", "src/data-science-models.txt"),
    ("data-science", "src/data-science-terms.txt"),
    ("data-science", "src/data-science-tools.txt"),
    ("google", "dict/google.txt"),
    ("gaming-terms", "dict/gaming-terms.txt"),
    ("cryptocurrencies", "dict/cryptocurrencies.txt"),
    ("kotlin", "dict/kotlin.txt"),
]

# Project-owned curated list: highest priority for both membership and canonical casing.
# Includes all legacy SUPPLEMENT_WORDS entries plus modern technical/AI/brand terms.
CURATED_WORDS: list[str] = [
    # Legacy SUPPLEMENT_WORDS (with canonical casing where standard)
    "AI", "Android", "API", "APIs", "app", "apps", "async", "await", "AWS", "Azure",
    "backend", "Bitcoin", "blog", "boolean", "browser", "bug", "bugfix", "cache",
    "callback", "ChatGPT", "CLI", "clone", "cloud", "code", "coder", "commit",
    "commits", "compile", "compiler", "config", "container", "COVID", "CPU", "crypto",
    "CSS", "dashboard", "data", "database", "dataset", "debug", "deploy", "deployment",
    "dev", "DevOps", "Discord", "Docker", "domain", "download", "emoji", "emojis",
    "endpoint", "enum", "env", "Excel", "Figma", "file", "files", "finetune",
    "firewall", "frontend", "GCP", "GIF", "GitHub", "GitLab", "Gmail", "GPU", "GPUs",
    "gradient", "hash", "hashmap", "host", "hostname", "HTML", "HTTP", "HTTPS",
    "image", "images", "index", "inference", "Instagram", "iOS", "iPad", "iPhone",
    "JSON", "Jupyter", "kernel", "Kotlin", "Kubernetes", "lambda", "latency", "lint",
    "Linux", "LLM", "LLMs", "login", "logout", "laptop", "laptops", "macOS",
    "Markdown", "Mastodon", "meme", "memes", "merge", "metadata", "microservice",
    "ML", "mobile", "modal", "model", "models", "mutex", "Netflix", "Node", "npm",
    "NPU", "NumPy", "OAuth", "onboarding", "OpenAI", "opensource", "Pandas",
    "password", "path", "payload", "PDF", "pipeline", "plugin", "podcast", "Postgres",
    "prompt", "prompts", "Python", "PyTorch", "query", "React", "README", "refactor",
    "regex", "repo", "repository", "runtime", "Rust", "sandbox", "screenshot", "SDK",
    "server", "serverless", "shell", "Slack", "smartphone", "Spotify", "SQL", "SSH",
    "startup", "string", "struct", "sushi", "Swift", "tablet", "tensor", "TensorFlow",
    "terminal", "thread", "TikTok", "token", "tokenizer", "TSV", "tweet", "tweets",
    "TypeScript", "Ubuntu", "UI", "Unicode", "upload", "URL", "USB", "UX", "variable",
    "vector", "vegan", "VPN", "VSCode", "webhook", "Webpack", "WebSocket", "WiFi",
    "Windows", "workflow", "workspace", "XML", "YAML", "YouTube", "Zoom",
    # Modern AI / ML / LLM
    "Anthropic", "Claude", "DeepSeek", "Gemini", "Ollama", "Cursor", "Perplexity",
    "Mistral", "Qwen", "Gemma", "PLaMo", "Llama", "HuggingFace", "GGUF", "GGML",
    "LoRA", "DoRA", "vLLM", "CUDA", "ROCm", "ONNX", "TensorRT", "Triton",
    "FlashAttention", "Whisper", "Midjourney", "LangChain", "LangGraph", "LlamaIndex",
    "Transformers", "Diffusers", "Accelerate", "PEFT", "Unsloth", "DeepSpeed",
    "Megatron", "SciPy", "Matplotlib", "Seaborn", "XGBoost", "LightGBM", "Optuna",
    "MLflow", "WandB", "Polars", "Parquet", "Arrow", "JSONL", "CPUs", "NPUs", "TPU",
    # ZeroConvert / Japanese IME ecosystem
    "ZeroConvert", "ZeroCon", "azooKey", "Zenzai", "Sudachi", "SudachiDict", "MeCab",
    "Mozc", "UniDic", "NEologd", "Wikidata", "Wikipedia", "Wiktionary",
    # Web / Frontend / Mobile / Cross-platform
    "JavaScript", "Tailwind", "NextJS", "Nuxt", "Vite", "Vitest", "Playwright",
    "Tauri", "Electron", "Wasm", "WASI", "WebAssembly", "WebGPU", "WebGL", "Svelte",
    "Astro", "Remix", "Prisma", "Drizzle", "ESLint", "Prettier", "Biome", "Rollup",
    "Esbuild", "Turbopack", "pnpm", "yarn", "Bun", "Deno", "GraphQL", "gRPC",
    "Protobuf", "Jetpack", "Compose", "Xcode", "SwiftUI", "Gradle", "Maven",
    "WordPress", "iPadOS", "MacBook", "AirPods", "AppleWatch", "iCloud", "OneDrive",
    "Dropbox",
    # Backend / Infra / Cloud / DB / DevTools
    "Cloudflare", "Vercel", "Netlify", "Supabase", "Firebase", "PostgreSQL", "MySQL",
    "SQLite", "DuckDB", "ClickHouse", "MongoDB", "DynamoDB", "Firestore", "BigQuery",
    "Snowflake", "Databricks", "Redis", "Kafka", "RabbitMQ", "Elasticsearch",
    "FastAPI", "Pydantic", "Tokio", "Cargo", "Rustup", "Clippy", "Serde", "Axum",
    "Actix", "Tonic", "Prost", "Clap", "Reqwest", "Rayon", "SQLx", "Neovim", "Tmux",
    "PowerShell", "WSL", "Debian", "Fedora", "ArchLinux", "Bitbucket", "Notion",
    "Linear", "Jira", "Confluence", "Datadog", "Sentry", "Grafana", "Prometheus",
    "Terraform", "Ansible", "Helm", "ArgoCD", "Istio", "Envoy", "Nginx", "Caddy",
    "Podman", "Colima", "OrbStack", "Tailscale", "WireGuard", "OpenSSH", "OpenSSL",
    "FFmpeg", "ImageMagick", "Pandoc", "Typst", "LaTeX", "KaTeX", "MathJax",
    "Mermaid", "Graphviz", "LLVM", "Clang", "GCC", "MSVC", "CMake", "Ninja", "Bazel",
    "SIMD", "Okta", "Keycloak", "JWT", "OIDC", "SAML", "CORS", "CSRF",
    "XSS", "DDoS", "DNS", "TCP", "UDP", "TLS", "SSL", "CDN", "WAF", "VPC", "IAM",
    "RDS", "EKS", "ECS", "GKE", "GCS", "REST", "CRUD", "ACID", "CQRS", "CVE", "SPDX",
    "JNI", "TSF", "IME", "APK", "IPA", "DMG", "EXE", "DLL", "SVG", "PNG", "JPEG",
    "WebP", "AVIF", "TOML", "UTF", "ASCII", "UUID", "ULID", "MIME", "NVMe", "SATA",
    "PCIe", "BIOS", "UEFI", "HDMI", "OLED", "HDR", "FPS", "DPI", "RGB", "RGBA",
    # Languages
    "CSharp", "FSharp", "PHP", "Ruby", "Perl", "Scala", "Elixir", "Erlang",
    "Haskell", "OCaml", "Zig", "Nim", "Julia", "MATLAB", "Verilog", "VHDL",
    # Social / SaaS / Global brands / Hardware / Gaming
    "Google", "Apple", "Microsoft", "Amazon", "Meta", "Tesla", "SpaceX", "Adobe",
    "Oracle", "Salesforce", "Atlassian", "JetBrains", "HashiCorp", "NVIDIA", "Intel",
    "Qualcomm", "MediaTek", "AMD", "ARM", "TSMC", "ASML", "PayPal", "LinkedIn",
    "WhatsApp", "Telegram", "Bluesky", "Threads", "Substack", "Shopify", "Stripe",
    "Twilio", "Blender", "Unity", "Unreal", "Godot", "Steam", "Xbox", "PlayStation",
    "Nintendo", "GeForce", "Radeon", "Ryzen", "Snapdragon", "ThinkPad", "Pixel",
    "Galaxy", "Xperia", "OnePlus", "Motorola",
    # Japanese brands / services / tech community
    "Mercari", "Zenn", "Qiita", "PayPay", "Rakuten", "Sony", "Panasonic", "Toshiba",
    "Hitachi", "Fujitsu", "NEC", "Canon", "Nikon", "Epson", "Yamaha", "Casio",
    "Seiko", "Toyota", "Honda", "Mazda", "Subaru", "Suzuki", "Uniqlo", "Muji",
    "Daiso", "Lawson", "Suica", "Pasmo", "Docomo", "SoftBank", "KDDI", "LINE",
    "NicoNico", "Pixiv", "Hatena", "Wantedly", "Connpass", "AtCoder", "DMM",
    "Abema", "TVer",
]

# Mirror of CONTRACTION_STEMS + DENIED_WORDS in windows/crates/shared/src/english_dictionary.rs
def load_rust_deny_lists() -> set[str]:
    rs_path = ROOT / "windows" / "crates" / "shared" / "src" / "english_dictionary.rs"
    text = rs_path.read_text(encoding="utf-8")
    denied: set[str] = set()
    for const_name in ("CONTRACTION_STEMS", "DENIED_WORDS"):
        m = re.search(rf"const {const_name}: &\[&str\] = &\[(.*?)\];", text, re.S)
        if not m:
            raise RuntimeError(f"Could not find {const_name} in {rs_path}")
        for w in re.findall(r'"([^"]+)"', m.group(1)):
            denied.add(w.lower())
    return denied


def fetch_cached(url: str, cache_path: Path) -> bytes:
    if cache_path.is_file():
        return cache_path.read_bytes()
    cache_path.parent.mkdir(parents=True, exist_ok=True)
    req = urllib.request.Request(url, headers={"User-Agent": USER_AGENT})
    with urllib.request.urlopen(req, timeout=60) as resp:
        data = resp.read()
    cache_path.write_bytes(data)
    return data


def read_wordfreq_top30k(gz_bytes: bytes) -> set[str]:
    raw = gzip.decompress(gz_bytes)
    pos = 0

    def read_val():
        nonlocal pos
        tag = raw[pos]
        pos += 1
        if tag <= 0x7F:
            return None
        if 0x80 <= tag <= 0x8F:
            return {read_val(): read_val() for _ in range(tag & 0x0F)}
        if 0x90 <= tag <= 0x9F:
            return [read_val() for _ in range(tag & 0x0F)]
        if 0xA0 <= tag <= 0xBF:
            n = tag & 0x1F
            s = raw[pos : pos + n].decode("utf-8")
            pos += n
            return s
        if tag == 0xC0:
            return None
        if tag in (0xC4, 0xD9):
            n = raw[pos]
            pos += 1
            s = raw[pos : pos + n].decode("utf-8")
            pos += n
            return s
        if tag in (0xC5, 0xDA):
            n = int.from_bytes(raw[pos : pos + 2], "big")
            pos += 2
            s = raw[pos : pos + n].decode("utf-8")
            pos += n
            return s
        if tag == 0xDB:
            n = int.from_bytes(raw[pos : pos + 4], "big")
            pos += 4
            s = raw[pos : pos + n].decode("utf-8")
            pos += n
            return s
        if tag == 0xCC:
            pos += 1
            return None
        if tag == 0xCD:
            pos += 2
            return None
        if tag == 0xCE:
            pos += 4
            return None
        if tag == 0xDC:
            n = int.from_bytes(raw[pos : pos + 2], "big")
            pos += 2
            return [read_val() for _ in range(n)]
        if tag == 0xDD:
            n = int.from_bytes(raw[pos : pos + 4], "big")
            pos += 4
            return [read_val() for _ in range(n)]
        if tag == 0xDE:
            n = int.from_bytes(raw[pos : pos + 2], "big")
            pos += 2
            return {read_val(): read_val() for _ in range(n)}
        raise ValueError(f"Unsupported msgpack tag {hex(tag)}")

    items = read_val()
    words: set[str] = set()
    for bucket in items[1:]:
        for w in bucket:
            if len(words) >= 30_000:
                return words
            if 2 <= len(w) <= 24 and w.isascii() and w.islower() and w.isalpha():
                words.add(w)
    return words


def has_internal_upper(word: str) -> bool:
    return any(c.isupper() for c in word[1:])


def is_clean_cspell_word(word: str) -> bool:
    if not re.match(r"^[A-Za-z]{3,24}$", word):
        return False
    # Reject noisy ALL_CAPS constants longer than 6 characters
    if word.isupper() and len(word) >= 7:
        return False
    transitions = sum(1 for a, b in zip(word, word[1:]) if a.isupper() != b.isupper())
    if transitions >= 5:
        return False
    return True


def is_clean_sudachi_word(word: str, part: str) -> bool:
    if not re.match(r"^[A-Za-z]{4,20}$", word):
        return False
    if word.isupper() and len(word) >= 7:
        return False
    transitions = sum(1 for a, b in zip(word, word[1:]) if a.isupper() != b.isupper())
    if transitions >= 4:
        return False
    if part == "core_lex" and word.islower():
        return False
    return True


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cache-dir", type=Path, default=Path("/tmp/dict_research"))
    parser.add_argument("--output", type=Path, default=DEFAULT_OUTPUT)
    args = parser.parse_args()

    denied = load_rust_deny_lists()

    # Load wordfreq top 30k strictly as an overlap filter (no wordfreq entries emitted).
    wf_url = (
        f"https://raw.githubusercontent.com/rspeer/wordfreq/"
        f"{WORDFREQ_COMMIT}/wordfreq/data/large_en.msgpack.gz"
    )
    wf_bytes = fetch_cached(wf_url, args.cache_dir / "large_en.msgpack.gz")
    wf30k = read_wordfreq_top30k(wf_bytes)

    # Map lowercase -> canonical display string (or lowercase when no special casing)
    entries: dict[str, str] = {}
    counts = {"curated": 0, "cspell": 0, "sudachi_small": 0, "sudachi_core": 0}

    # 1. Curated list (highest priority, allows 2-char tech terms like AI, UI, UX, ML)
    for w in CURATED_WORDS:
        if not re.match(r"^[A-Za-z]{2,24}$", w):
            raise ValueError(f"Invalid curated word: {w}")
        lo = w.lower()
        if lo in denied:
            raise ValueError(f"Curated word is in deny list: {w}")
        if lo not in entries:
            entries[lo] = w
            counts["curated"] += 1

    # 2. cspell-dicts (MIT)
    for pkg, rel in CSPELL_SOURCES:
        url = (
            f"https://raw.githubusercontent.com/streetsidesoftware/cspell-dicts/"
            f"{CSPELL_COMMIT}/dictionaries/{pkg}/{rel}"
        )
        cache_file = args.cache_dir / "cspell" / f"{pkg}__{rel.replace('/', '_')}"
        raw = fetch_cached(url, cache_file)
        text = (
            gzip.decompress(raw).decode("utf-8", errors="replace")
            if rel.endswith(".gz")
            else raw.decode("utf-8", errors="replace")
        )
        for raw_line in text.splitlines():
            line = raw_line.strip()
            if not line or line.startswith(("#", "!", "~")) or "->" in line:
                continue
            w = line.lstrip("+~").rstrip("+")
            if not is_clean_cspell_word(w):
                continue
            lo = w.lower()
            if lo in denied or lo in entries:
                continue
            if lo in wf30k:
                # Only keep canonical casing for clear mixed-case proper/tech names
                # already in wordfreq (e.g. DuPont, FedEx, MasterCard, SaaS).
                if has_internal_upper(w) and not w.isupper() and w[0].isupper():
                    entries[lo] = w
                    counts["cspell"] += 1
                continue
            entries[lo] = w
            counts["cspell"] += 1

    # 3. SudachiDict Full 20260723 (Apache-2.0): small_lex nouns + core_lex proper nouns
    for part, key in (("small_lex", "sudachi_small"), ("core_lex", "sudachi_core")):
        url = f"https://sudachi.s3.ap-northeast-1.amazonaws.com/sudachidict-raw/{SUDACHI_VERSION}/{part}.zip"
        zbytes = fetch_cached(url, args.cache_dir / f"{part}.zip")
        with zipfile.ZipFile(io.BytesIO(zbytes)) as zf:
            with zf.open(zf.namelist()[0]) as fp:
                for line in io.TextIOWrapper(fp, encoding="utf-8"):
                    cols = line.strip().split(",")
                    if len(cols) < 13 or cols[5] != "名詞":
                        continue
                    if part == "core_lex" and cols[6] != "固有名詞":
                        continue
                    surf = cols[4]
                    if not is_clean_sudachi_word(surf, part):
                        continue
                    lo = surf.lower()
                    if lo in denied or lo in entries or lo in wf30k:
                        continue
                    entries[lo] = surf
                    counts[key] += 1

    # Deterministic order: curated first (preserving order), then remaining sorted by lowercase
    curated_lowers = [w.lower() for w in CURATED_WORDS]
    seen_curated: set[str] = set()
    ordered: list[str] = []
    for lo in curated_lowers:
        if lo not in seen_curated:
            seen_curated.add(lo)
            ordered.append(entries[lo])
    for lo in sorted(k for k in entries if k not in seen_curated):
        ordered.append(entries[lo])

    canonical_count = sum(1 for w in ordered if any(c.isupper() for c in w))
    header = [
        "# zerocon-english-supplement v1",
        "# Generated by scripts/build_english_supplement.py",
        f"# Sources: ZeroCon curated ({counts['curated']}), "
        f"cspell-dicts@{CSPELL_COMMIT[:12]} MIT ({counts['cspell']}), "
        f"SudachiDict Full {SUDACHI_VERSION} Apache-2.0 "
        f"(small_lex={counts['sudachi_small']}, core_lex={counts['sudachi_core']})",
        f"# Total entries: {len(ordered)} (with canonical casing: {canonical_count})",
    ]
    args.output.parent.mkdir(parents=True, exist_ok=True)
    args.output.write_text("\n".join(header + ordered) + "\n", encoding="utf-8", newline="\n")
    size_kb = args.output.stat().st_size / 1024
    print(f"Wrote {args.output}: {len(ordered)} entries ({canonical_count} canonical), {size_kb:.1f} KiB")
    print("Breakdown:", counts)


if __name__ == "__main__":
    main()
