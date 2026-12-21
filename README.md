# RouterX-Zero

A local AI gateway written in Rust, for desktop and Android.

- 设计文档：[docs/DESIGN.md](docs/DESIGN.md)
- 许可：GPL-3.0-only（见 [LICENSE](LICENSE)）
- UI：Slint + Material Design 3（`ui-libraries/material`，MIT，见其中 LICENSE.md）

## 构建

```bash
cargo build -p rx-desktop
cargo run -p rx-desktop
```

## Gemini 原生协议

网关支持 Gemini `generateContent` 与 `streamGenerateContent` 上游，也支持原生入站 `/v1beta/models/{model}:generateContent`、`/v1beta/models/{model}:streamGenerateContent` 以及模型列表接口。自定义供应商的 `protocol` 填 `gemini`，API Key 默认通过 `x-goog-api-key` 发送；`authMode` 可用 `x-goog-api-key`、`bearer`、`headers` 或 `none`。原生 Gemini 到 Gemini 保留多模态 Part、`thoughtSignature`、grounding、安全反馈和原生配置；文本、图片输入、函数调用、thinking 及缓存用量可与 Chat / Messages / Responses 转换。函数调用的 `thoughtSignature` 可通过 Chat / Responses 的 `extra_content.google.thought_signature` 往返，原生接口不改动签名。

原生专用的音视频、PDF、代码执行等 Part 不会在跨协议时静默丢弃：无法表达时明确返回错误，请改走原生 Gemini 接口。本次支持 `generateContent`、SSE 形式的 `streamGenerateContent` 及本地模型目录，不包含 Files、Live、Interactions 或 Antigravity 登录接口。

```bash
rx provider add google --base-url https://generativelanguage.googleapis.com --protocol gemini --auth-mode x-goog-api-key --key "$GEMINI_API_KEY" --model gemini-2.5-flash
rx test google/gemini-2.5-flash --prompt "hello" --stream
```

原生 SDK 连接示例（API Key 填网关 Key，供应商 Key 只存在网关配置中）：

```python
from google import genai
from google.genai import types

client = genai.Client(
    api_key="<网关 Key>",
    http_options=types.HttpOptions(base_url="http://127.0.0.1:3435", api_version="v1beta"),
)
response = client.models.generate_content(model="google/gemini-2.5-flash", contents="hello")
print(response.text)
```

省略 `authMode` 或填 `auto` 时，Gemini 使用 `x-goog-api-key`，Chat / Responses 使用 Bearer，Messages 使用 `x-api-key`。`baseUrl` 可填主机根地址，或带 `/v1`、`/v1beta`、`/v1alpha` 的地址。

## CLI（无头）

```bash
cargo build -p rx-cli --release
rx --data ~/.local/share/routerx-zero info

rx serve --addr 127.0.0.1:3435
rx provider list | show <id> | add <id> --base-url URL --key KEY --model M | add-builtin <id> | remove <id> | enable <id> | disable <id>
rx key add <provider> <value> | list <provider> | remove <provider> <id> | enable/disable
rx account add <provider> --label L --access TOKEN | list | remove | enable/disable
rx model list | add <provider> <model>... | remove <provider> <model>...
rx group list | add <id> --strategy order|rotate|usage|manual --target p/m ... | pick <id> <target> | remove <id>
rx config path | show [--show-secrets] | validate | set <key> <value>
rx test <model> [--prompt P] [--stream]
rx usage summary [--days N] | rows [--limit N] | heatmap | csv --kind all|failures|summary [--out FILE]
rx privacy test <text>
rx backup export <file> --password P | import <file> --password P [--overwrite]
rx doctor
```
