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
