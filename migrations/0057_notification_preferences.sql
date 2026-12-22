-- 0057: E04 通知资格链用户偏好：非关键通知总开关（默认开启）
ALTER TABLE user_preferences
    ADD COLUMN IF NOT EXISTS notifications_enabled BOOLEAN NOT NULL DEFAULT TRUE;
