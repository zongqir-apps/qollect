# Qollect Collector 服务端规范（`collector/`）

Collector 是独立演化的 Go 自托管采集与归档服务（`/healthz`、`/v1/clipboard-events`），**不属于 GPUI 桌面客户端构建或发版流程**。

## 1. 改动与部署前必读

当任务涉及 `Collector`、剪贴板上传、服务器部署、Docker、Docker Compose、HTTPS、Caddy、日志归档或服务端 AI 分析时，**必须先完整阅读 [README.md](README.md)**，再按场景读取：

1. **服务器已有 Caddy/Nginx 反向代理**：读 [docker-compose.yml](docker-compose.yml) 与 [.env.example](.env.example)（仅绑定 `127.0.0.1`，由现有反代提供 HTTPS）。
2. **服务器无现成反代**：读 [docker-compose.standalone.yml](docker-compose.standalone.yml)、[Caddyfile](Caddyfile) 与 [.env.example](.env.example)（自带 Caddy 占用 `80/443`）。
3. **变更接收/鉴权/截断/归档/保留行为**：读 [main.go](main.go) 与 [main_test.go](main_test.go)。
4. **发布 Collector 镜像**：读 [../.github/workflows/collector-image.yml](../.github/workflows/collector-image.yml)（由 `collector-v*` 标签触发，与桌面端 Release 独立）。

## 2. 部署红线与本地门禁（T3）

- 两种 Compose 模式只能二选一；已有 Caddy 的服务器严禁启动 standalone 模式；
- 生产环境严禁将 Collector 纯 HTTP 端口直接暴露公网；`QOLLECT_TOKEN` 必须在服务器 `.env` 设为长随机值；
- 仅改 `collector/**` 时本地只需跑 T3 门禁（跳过全部 Rust 与 Windows 检查）：

```bash
cd collector && go vet ./... && go test -race ./...
```
