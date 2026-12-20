# Project State

> 状态板：当前阶段、本轮范围、未决决策、已知技术债、验证入口、下一步。
> 新会话/新代理接手顺序：个人规则 → 项目 `AGENTS.md` → 本文件 → 最近提交。

## 当前阶段

建设期（后台运营能力收敛 + 数据/状态契约统一）。

## 当前目标

- 后台四页（频道群组 / 内容索引 / 收录审核 / 处置风险）与四榜共用同一套状态、标记、单元格契约。
- 全局可见性状态只有两态：`已索引 / 已隐藏`。

## 已完成（最近）

- 通知层落地：`notify.rs` + `bot_jobs` 的 `notify` 分支 + 模板存 `app_settings.notify_templates`（系统设置页可编辑）；已接入审核结果 / 封禁解封 / 提现结果 / 子 Bot 资料漂移 / 关键词到期；索引过滤提前到候选源（已隐藏不占召回名额）。

- `1852542` 全局可见性状态收敛（迁移 `0048`：`tg_peers.status` / `indexed_documents.status` = `indexed|hidden`；`admission_reviews.flow_status` 去 `down`；新增 `tg_users` 昵称缓存）。
- 标记列唯一推导 `sousou_algo::peer_marks` / `document_marks`（主体 15 类、内容 4 类）。
- 渠道/来源/类型/内容统一两行单元格（上昵称站内、下用户名外链；无用户名两行同一站内链接）。
- 收录审核只保留审核流程 4 状态（已通过退出工作台）；类型/分类只读、改到抽屉；去掉来源选择器。
- `内容收录` 改名 `内容索引`；四榜列与来源页对齐；频道/群组榜单去类型选择器；频道群组去内容筛选；评级 chip 只读。
- 用户列表 `x/x/x` 跳频道群组。

## 下一步（已确认待做，按顺序）

1. **导航顺序调整（下次开发先做）**：运维管理子导航中把「收录审核」上移到「内容索引」上方、「频道群组」下方。
   目标顺序：`用户列表 / 频道群组 / 收录审核 / 内容索引 / 处置风险 / 规则中心`。
   改动点：`admin.js` 的 `NAV_GROUPS` 中 `运维管理` 的 `sections` 数组；`SECTIONS` 声明顺序（可选）；`docs/admin-navigation.md` 同步。
2. （待用户拍板）下一批功能候选见下方「候选」。
3. （待用户拍板）审核结果回推提交人（UI 已写「驳回时必填，会推送给提交人」，后端尚未发送）。
4. （待用户拍板）用户封禁接入拦截（TD-013，目前只记录不生效）。
5. （待用户拍板）内容级审核（全采阶段内容准入；当前内容只有索引开关，无内容级审核状态）。

## 未决决策

- 内容级审核是否现在做（涉及 `indexed_documents` 增内容审核状态 / 或复用 `admission_reviews` 之外的新事实源；属结构改，需先给方案）。
- 榜单默认状态是否保持「全部状态」（当前已按用户确认改为默认全部）。

## 已知技术债 / 已知缺口（来自代码核查，2026-12-21）

- 审核通过/驳回**没有**回推提交人（`admin_review_admission` 无发送逻辑）。
- `user_bans` 只写不读：Bot 搜索 / MiniApp / 广告都不检查封禁。
- 风险预警 `risk_warning` 事件只有种子数据，无算法触发（TD-014）。
- 子 Bot 渠道收益/`total_queries` 未汇总、BOT 列表无渠道收益列（TD-015）。
- `tg_users` 只有用户下次与 Bot/MiniApp 交互才写入昵称；历史用户回退 UID。
- env 主 Bot 的 `bot_name` 为空（渠道昵称列回退 `@username`）。
- 内容级「安全红线/违规广告/诈骗·赌博/低质/关键词堆砌」在入库时被丢弃，库里没有这些行，故内容标记只显示 4 类。

## 验证入口

```bash
# Windows：先 vcvars64，再 CARGO_PROFILE_DEV_DEBUG=0
cargo check --workspace
cargo test --workspace
node --check crates/sousou-admin/src/admin/admin.js
cargo build -p sousou-server   # 前端 include_str! 嵌入，改 admin.js 必须重建并重启
```

本地服务：`PORT=18088 target/debug/sousou.exe`；健康检查 `GET /api/health`；后台接口需 `x-admin-token`。

## 最后更新

2026-12-21
