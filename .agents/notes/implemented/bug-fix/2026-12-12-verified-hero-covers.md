# Agent Note: 推荐封面预检 / Hero cover preflight

Status: implemented

## Problem

首个合法 URL 可能返回 418。轮换保留旧条目时，即使找到了同名同年替代图也会继续展示坏图。

The first syntactically valid URL can return 418. Rotation can retain that URL even when another source has artwork for the exact title and year.

## Decision

仅在运营显式授权图片主机时由生成器串行预检，复用上传校验和哈希存储。公开请求只读快照。按原有榜单顺序在同一作品内有限换图，保留健康旧榜。

Only explicit image host approval enables serial checks during generation. Reuse upload validation and hashed storage. Public reads consume the snapshot. Bound retries to the same work in ranking order and retain healthy prior entries.

## Alternatives considered

手工上传可以逐张核对授权，但无法检验自动选图。客户端重试能反映当地连通性，却会使游客重复访问失败主机。

Manual upload supports individual rights review but bypasses automatic selection. Client retries see local connectivity but multiply traffic to failing hosts.

## Consequences

预检消耗时间和持久卷空间。仅核准可公开再分发的主机，固定连接地址，限制请求量、时间和像素。迁入旧榜时为旧图预留次数，仍无法维持席位就保留整份旧快照，旧远程图可能继续失效。同名不同年占用每日两个轮换名额之一。

Preflight consumes time and persistent storage. Approve only hosts licensed for redistribution, pin addresses and bound attempts, time and pixels. Reserve attempts for remote chart migration. A shortfall preserves the entire previous snapshot, whose remote images may still fail. A remake consumes one of two daily rotation slots.

## Verification

本地榜单与 CMS 输入经过 cron 生成六张可解码图片，游客与账号同序，拒绝游客点播，授权后可读合成媒体。

Local chart and CMS inputs yield six decodable images through cron, identical guest and account order, guest playback denial and entitled access to synthetic media.

复验命令与边界见 [验收说明](../../../../docs/home-hero-preflight.md)。外部 TLS 和原生首帧须另验。

See the [local guide](../../../../docs/home-hero-preflight.md) for commands and limits. External TLS and the native first frame require separate checks.
