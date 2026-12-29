-- ============================================================================
-- 0069: 「命令是主体」五张表（docs/command-subject-contract.md §5）
--
-- 这五张表是「编排」的全部持久化面：哪句话被改了（copy_override）、
-- 编排新建了哪些按钮（nav_button）、给了哪些入口（entry）、发布快照（revision）、
-- 流程会话（session）。
--
-- 命令清单 / 流程骨架 / 默认文案 / 主页默认按钮 **不进 DB**（代码是唯一真源）。
-- 与旧 memory 模型不共存：旧 MenuDoc 页面树按契约 §11 删掉，本迁移只建新表。
-- ============================================================================

-- 1. 话术覆盖：只覆盖代码里定义的东西（command / step / button）。
CREATE TABLE IF NOT EXISTS copy_override (
    menu_id      BIGINT NOT NULL,
    target_kind  TEXT   NOT NULL CHECK (target_kind IN ('command', 'step', 'button')),
    target_id    TEXT   NOT NULL,
    field        TEXT   NOT NULL CHECK (field IN (
                     'description', 'entry_hint', 'title', 'prompt', 'placeholder', 'hint', 'label'
                 )),
    value        TEXT   NOT NULL,
    updated_at   TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    PRIMARY KEY (menu_id, target_kind, target_id, field)
);

-- 2. 编排新建的按钮（主页 / 启动欢迎 / 命令步骤共用）。
CREATE TABLE IF NOT EXISTS nav_button (
    id           BIGSERIAL PRIMARY KEY,
    menu_id      BIGINT NOT NULL,
    owner_kind   TEXT   NOT NULL CHECK (owner_kind IN ('home', 'start_welcome', 'command_step')),
    owner_id     TEXT   NOT NULL DEFAULT '',
    binding_kind TEXT   NOT NULL CHECK (binding_kind IN ('command', 'url')),
    binding_ref  TEXT   NOT NULL,
    label        TEXT   NOT NULL,
    sort         INT    NOT NULL DEFAULT 0,
    created_at   TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at   TIMESTAMPTZ NOT NULL DEFAULT NOW()
);
CREATE INDEX IF NOT EXISTS nav_button_menu_owner_idx
    ON nav_button (menu_id, owner_kind, owner_id, sort);

-- 3. 编排授予的额外入口（斜杠不进表）。
CREATE TABLE IF NOT EXISTS entry (
    menu_id    BIGINT NOT NULL,
    kind       TEXT   NOT NULL CHECK (kind IN (
                   'command_menu', 'chat_menu_button', 'deep_link', 'start_flow'
               )),
    ref        TEXT   NOT NULL DEFAULT '',
    published  BOOLEAN NOT NULL DEFAULT TRUE,
    sort       INT    NOT NULL DEFAULT 0,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    PRIMARY KEY (menu_id, kind, ref)
);

-- 4. 发布快照：把覆盖 / 导航按钮 / 入口（含 start_flow）三张表当前值拍成 payload。
CREATE TABLE IF NOT EXISTS revision (
    id           BIGSERIAL PRIMARY KEY,
    menu_id      BIGINT NOT NULL,
    payload      JSONB  NOT NULL,
    published_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    published_by BIGINT
);
CREATE INDEX IF NOT EXISTS revision_menu_idx ON revision (menu_id, id DESC);

-- 5. 流程会话：一次交互 = 一条 session（run）。
--    `(user_id, chat_id)` 只保留一条 active（开新流程 = 旧 active 置 cancelled）。
CREATE TABLE IF NOT EXISTS session (
    id           BIGSERIAL PRIMARY KEY,
    menu_id      BIGINT NOT NULL,
    revision_id  BIGINT NOT NULL,
    user_id      BIGINT NOT NULL,
    chat_id      BIGINT NOT NULL,
    command      TEXT   NOT NULL,
    step_id      TEXT   NOT NULL DEFAULT '',
    data         JSONB  NOT NULL DEFAULT '{}'::jsonb,
    status       TEXT   NOT NULL DEFAULT 'active'
                      CHECK (status IN ('active', 'done', 'cancelled', 'expired')),
    expires_at   TIMESTAMPTZ NOT NULL,
    created_at   TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at   TIMESTAMPTZ NOT NULL DEFAULT NOW()
);
CREATE INDEX IF NOT EXISTS session_active_idx
    ON session (user_id, chat_id) WHERE status = 'active';
