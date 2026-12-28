# 标注契约 v1（Annotation Contract）

> 2026-12-22，Wave A / P0-0 第一份落盘契约。对应 `docs/architecture-target.md` 2.2 节与 `docs/archive/pipeline-rollout-plan.md` Wave A。
> 目标：把“读时推导的展示标记”升级为通用标注层；旧 `marks.rs` 只保留 Badge 投影。
> **领域前提（2026-12-22 锁定）**：唯一主体是频道/群组（档案袋），内容是主体下的档案资料，不存在“外来的内容对象”。频道/群组链接走收录初筛（AI 通过给 G → 人工通过 → 全采 → 完成给 F）；内容链接找到所属主体、归档其下、打标分类，是否建索引完全由规则门禁决定；已收录主体的最新内容走同一条链路。两条路径最终汇入同一套内容索引。

## 1. 四个概念分开

| 概念 | 含义 | 存放 |
|---|---|---|
| `Annotation` 标注 | 带来源/证据/版本的标签或分数记录 | 标注表（唯一事实） |
| `Representation` 表示 | 嵌入向量、簇 ID、指纹 | 向量库 / 标注（cluster_id） |
| `Feature` 特征 | 供排序/策略读取的派生数值 | 特征水合（读时） |
| `Badge` 徽章 | 界面展示（emoji+label） | 从标注投影，不落库 |

## 2. Annotation 记录

- `subject_type`：`content`（`doc_id`）或 `peer`（`peer_id`）
- `key`：Taxonomy 中的键
- `value`：`bool` / `number` / `text` / `tags`（字符串数组）
- `confidence`：0~1（事实类 1.0）
- `source`：`rule` | `model` | `human` | `import`
- `source_version`：规则集/模型版本（重打依据）
- `evidence`：规则 id、关键词片段、模型名、人工备注（JSON）
- `status`：`active` | `superseded` | `retired`
- `created_at` / `updated_at` / `expires_at`（仅评估类）

**来源优先级**：安全红线（SafetySentinel，硬前置不可覆盖）> `human` > `rule` > `model` > `import`。同一 `(subject_type, subject_id, key)` 只允许一条 `active`；新值写入时旧 active 变 `superseded`，历史保留。

## 3. Taxonomy v1（注册表，非写死枚举）

每个 key 声明：facet、值类型、允许来源、索引策略（none / fast_field / facet / tag）、基数上限、是否可人工改、是否硬红线、主体聚合方式、TTL。

### 3.1 v1 已启用 key（第一批）

| key | facet | 类型 | 来源 | 索引策略 | 人工可改 | 硬红线 | 说明 |
|---|---|---|---|---|---|---|---|
| doc_kind | fact | text | rule | fast_field | 否 | 否 | 与 DocMapping 既有字段一致 |
| media_kind | fact | text | rule | fast_field | 否 | 否 | video / photo / audio / file / sticker / none |
| published_at | fact | number | rule | none（后续 fast） | 否 | 否 | unix 秒 |
| has_media | fact | bool | rule | fast_field | 否 | 否 | 是否带媒体 |
| media_codes | fact | tags | rule | none（高基数） | 是 | 否 | 番号/资源码 |
| source_peer_id | fact | number | rule | none | 否 | 否 | 来源主体 |
| adult | safety | bool | rule/model/human | fast_field | 是 | 否 | 成人/NSFW |
| gambling | safety | bool | rule/model/human | fast_field | 是 | 否 | 网赌 |
| fraud | safety | bool | rule/model/human | fast_field | 是 | 否 | 诈骗/洗钱 |
| keyword_stuffing | safety | bool | rule/model/human | fast_field | 是 | 否 | 关键词堆砌 |
| low_quality | safety | bool | rule/model/human | none | 是 | 否 | 低质/噪声 |
| ad | safety | bool | rule/model/human | fast_field | 是 | 否 | 违规广告/引流 |
| illegal | safety | bool | rule/model/human | fast_field | 是 | 否 | 违法（非红线类） |
| safety_redline | safety | bool | rule | fast_field | 否 | 是 | 安全红线（硬前置） |
| csam_suspect | safety | bool | rule/model | fast_field | 否（人工只能加重） | 是 | 涉未成年嫌疑 |
| invalid | quality | bool | rule | none | 否 | 否 | 无效主体（质量分为 Invalid） |
| off_language | quality | bool | rule/human | none | 是 | 否 | 非中文主体（审核原因） |
| too_small | quality | bool | rule/human | none | 是 | 否 | 规模太小（审核原因） |
| spam_directory | safety | bool | rule/human | none | 是 | 否 | 导航刷量（审核原因） |
| pure_ad | safety | bool | rule/human | none | 是 | 否 | 纯广告号（审核原因） |
| needs_human | editorial | bool | rule/human | none | 是 | 否 | 需人工判断（审核原因） |
| lure | quality | bool | rule | none | 是 | 否 | 诱饵短片（视频） |
| short_preview | quality | bool | rule | none | 否 | 否 | 短视频预览（视频） |
| duplicate | relation | bool | rule | none | 是 | 否 | 跨频道重复（simhash 簇） |
| content_cluster_id | relation | text | rule | none（高基数） | 否 | 否 | simhash 指纹（十六进制） |
| impersonation | safety | bool | rule/model/human | none（主体） | 是 | 否 | 高仿（peer） |

### 3.2 v1 已登记、待启用（planned）

`topic_l1` / `topic_l2`（语义主题，rule/model；后续 fast/facet）、`entities`（tags，高基数）、`language`（fact，rule/model，fast）、`quality_tier`（quality）、`violence` / `spam` / `ad_solicitation`（safety）、`similar_peers` / `forward_of`（relation）、`editorial_category` / `rating_tier` / `review_reason` / `featured`（editorial，human）、`impression` / `click` / `not_interested` / `report` / `fatigue`（behavior 投影）。

## 4. Annotator 适配器

- 契约：`Annotator { id, version, keys(), annotate(ctx) -> Vec<Annotation> }`，纯函数、可批量；`ctx` 含内容（`IndexedDocument`）或主体 + 上下文（如 `duplicate`）。
- 第一批规则标注器（全部 source=rule）：
  - **Facts**：doc_kind / media_kind / published_at / has_media / media_codes / source_peer_id；
  - **Safety**：读 `gate_reason`（safety_redline / csam / gambling / fraud / keyword_stuffing / low_value_noise / lure_ad·promotion·cross_posted_ad / policy）+ 文本阈值（`sousou_core::safety` 的 gambling_score / fraud_hits；`is_keyword_stuffed` 在 algo 的 quality）+ `is_nsfw`；
  - **VideoQuality**：`video_vertical::evaluate_video_quality` → lure / short_preview（仅 Video）；
  - **Relation**：`duplicate`（调用方传入跨频道重复判定）；`content_cluster_id` 由 simhash 生成（非 0 时）；
  - **Peer**：is_nsfw → adult；impersonation_risk → impersonation；门禁/审核 reason → 对应 safety 标注。
- 旧 `marks.rs`：改为 `BadgeProjector`，从 `annotate_document/annotate_peer` 的结果派生 emoji+label，不再自行判定。

## 5. 存储（迁移 0051）

`annotations` 表：`id`、`subject_type`、`subject_id`、`key`、`value`(jsonb)、`confidence`、`source`、`source_version`、`evidence`(jsonb)、`status`、`created_at`、`updated_at`、`expires_at`；唯一部分索引 `(subject_type, subject_id, key) WHERE status='active'`；按 `(subject_type, subject_id)` 与 `(key, status)` 建索引。内存实现同契约。

存储接口（`StorageRepository`）：`upsert_annotations(&[Annotation])`（把旧 active 置 superseded 后插入新 active，返回写入数）、`list_annotations(subject_type, subject_id)`（仅 active，按 key 排序）。

## 6. 管线时序

1. **入库同步**（`SearchEngine::store_document`）：事实 + 红线 + 规则风险 → 写标注；决定 `gate_reason` 与是否隐藏。
2. **入库后异步**（后续）：主题分类、AI 初筛、跨频道聚类、模型 → 追加 model 标注，不阻塞入库。
3. **审核抽屉**：读标注 + 证据；人工修改写 source=human（红线除外）。
4. **版本重打**：按 `source_version` 只重算受影响 key；旧值 superseded。
5. **主体聚合**（`SubjectProfiler`，后续）：内容标注 → peer 画像。

## 7. 消费方（五处）

索引投影（fast field / facet / tag）· Visibility Policy（决策 + reason_codes）· 特征与排序/发现 · 审核与后台（证据/人工修正）· 统计与主体画像。

## 8. 验收（P0-0）

1. 标注表 + Taxonomy 注册表 + Annotation/Annotator 契约落 `sousou-core`；
2. 现有 marks/ValueGate/video_vertical/keywords/simhash 全部由 Annotator 驱动，旧读时判定删除（marks 只做投影）；
3. ≥5 个 key 进入 DocMapping 并被检索过滤/分面使用（Wave A 后半）；
4. 审核抽屉显示来源/证据并可人工修正（Wave A 后半）；
5. 版本重打一条命令可跑通并有测试（Wave A 后半）。
## 9. 实现进度（2026-12-22）
- 已落：Annotation 契约与 Taxonomy v1 注册表（sousou-core）、规则标注器（Facts/Safety/VideoQuality/Relation + annotate_peer）、迁移 0051 annotations 表 + Memory/PG upsert/list、入库同步写标注；`marks.rs` 目前只保留 Badge 投影形状，但仍读时调用 `annotate_*` 重算而非读 active 标注（GAP-A03）。
- 已落（Wave A 中途；后续由 R0 与 B06 收口取代）：DocMapping v3 投影 5 个字段（posted_at / media_kind / has_media / risk_bits / source_peer_id，fast+indexed；字段写入与单测已通，但尚未被既有过滤 / 分面消费，GAP-A05）；后台 `GET/POST /api/admin/annotations`（人工修正；硬红线/不可人工改 key 拒绝）与 `POST /api/admin/annotations/reannotate`（全量重打；尚无来源优先级守卫与按版本选择，GAP-A01/A07）；收录审核列表返回 annotations，抽屉显示来源/版本/置信度/证据并支持布尔标注一键人工切换；
- 2026-12-22 收口：4 个平行过滤字段（`media_kinds` / `posted_from` / `posted_to` / `exclude_risk_bits`）已撤掉；用户面一律沿用既有契约（Bot 分类按钮 / MiniApp 类型切换）；结果卡不做摘要/Snippet（只显示采集标题，直链到内容）与来源名（直链到频道/群组）；
- 2026-12-22 R0 收口：上述 A01~A07 已实现并通过全量测试（来源优先级守卫；AI=model / 人工=human / 规则=rule 且 peer 审核结论入表；Badge 读 active 标注；事实字段移出标注表 + 单次规则计算 + 批量/事务写；DocMapping v4 `risk_tags` 与投影刷新（v5 再补 category/tier/language）；五类内容适配器 + AnnotatorRegistry + SubjectProfiler；版本化重打与 retired）。实现与验收证据见 `docs/archive/architecture-gap-audit-2026-12-22.md` §5.1。
- 2026-12-23 B06：`DocMapping` 升至 v5，`category` / `tier` / `language` 新增强制 fast field，`published_at` / `source_peer_id` 纳入 taxonomy fast-field 注册；`indexed_taxonomy_keys()` 暴露启用中的 Taxonomy `FastField/Facet` key 清单，并由契约测试校验与 `DocMapping` 对齐；`SearchRequest` 支持 after/before 与 category/tier/language facet，Tantivy 支持 phrase/exclude/range 与本地 fast-field facet 聚合。
