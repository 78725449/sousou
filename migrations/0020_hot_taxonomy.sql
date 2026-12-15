-- ============================================================================
-- 0020: hot taxonomy — 热搜榜配置（关键词归类/置顶/隐藏/权重）与热点分类管理。
-- 分类是编排资产：顺序固定、可人工新增；热搜词只做归类，不自动增删分类。
-- ============================================================================

CREATE TABLE IF NOT EXISTS hot_categories (
    id BIGSERIAL PRIMARY KEY,
    slug TEXT NOT NULL UNIQUE,
    emoji TEXT NOT NULL DEFAULT '',
    name TEXT NOT NULL,
    keywords JSONB NOT NULL DEFAULT '[]'::jsonb,
    sort INT NOT NULL DEFAULT 0,
    enabled BOOLEAN NOT NULL DEFAULT TRUE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TABLE IF NOT EXISTS hot_keyword_meta (
    keyword TEXT PRIMARY KEY,
    category_id BIGINT REFERENCES hot_categories(id) ON DELETE SET NULL,
    pinned BOOLEAN NOT NULL DEFAULT FALSE,
    hidden BOOLEAN NOT NULL DEFAULT FALSE,
    weight INT NOT NULL DEFAULT 0,
    sort INT NOT NULL DEFAULT 0,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

INSERT INTO hot_categories (slug, emoji, name, keywords, sort) VALUES
('hot-01','🔍','同城交友','["同城交友","同城群","附近交友","交友群","同城约"]'::jsonb,10),
('hot-02','🔞','成人内容','["成人内容","18+","成人视频","福利资源","成人频道"]'::jsonb,20),
('hot-03','🧩','兴趣社区','["兴趣社区","兴趣群","爱好者","同好","交流群"]'::jsonb,30),
('hot-04','🍉','新闻吃瓜','["新闻吃瓜","吃瓜","爆料","热搜","资讯"]'::jsonb,40),
('hot-05','🎵','音乐分享','["音乐分享","无损音乐","音乐","歌单","MV"]'::jsonb,50),
('hot-06','🎬','影视资源','["影视资源","高清电影","电影","电视剧","中字"]'::jsonb,60),
('hot-07','₿','币圈区块链','["币圈区块链","Web3","比特币","以太坊","链上"]'::jsonb,70),
('hot-08','💻','编程开发','["编程开发","Rust","Python","编程","开源"]'::jsonb,80),
('hot-09','📌','招聘求职','["招聘求职","招聘","求职","兼职","远程工作"]'::jsonb,90),
('hot-10','🎮','游戏娱乐','["游戏娱乐","游戏","手游","Steam","开黑"]'::jsonb,100),
('hot-11','🌐','科学上网','["科学上网","节点","代理","机场","VPN"]'::jsonb,110),
('hot-12','🚀','科技前沿','["科技前沿","AI","科技","数码","前沿"]'::jsonb,120),
('hot-13','💰','金融投资','["金融投资","股票","外汇","投资","量化"]'::jsonb,130),
('hot-14','✨','二次元动漫','["二次元动漫","二次元","动漫","番剧","漫画"]'::jsonb,140),
('hot-15','📖','小说阅读','["小说阅读","小说","网文","言情","玄幻"]'::jsonb,150),
('hot-16','📺','主播直播','["主播直播","直播","主播","才艺","PK"]'::jsonb,160),
('hot-17','🤖','人工智能','["人工智能","AI","大模型","ChatGPT","DeepSeek"]'::jsonb,170),
('hot-18','🏛️','政治时事','["政治时事","时事","国际","评论","新闻"]'::jsonb,180),
('hot-19','🛍️','电商好物','["电商好物","电商","优惠","好物","折扣"]'::jsonb,190),
('hot-20','🧰','软件工具','["软件工具","软件","工具","插件","开源软件"]'::jsonb,200),
('hot-21','🎓','教育学习','["教育学习","学习","课程","考研","英语"]'::jsonb,210),
('hot-22','🏃','健康运动','["健康运动","健身","跑步","运动","养生"]'::jsonb,220),
('hot-23','🍜','美食旅行','["美食旅行","美食","旅行","探店","攻略"]'::jsonb,230),
('hot-24','🎨','设计创意','["设计创意","设计","创意","UI","PS"]'::jsonb,240),
('hot-25','❤️','情感交流','["情感交流","情感","恋爱","树洞","倾诉"]'::jsonb,250),
('hot-26','📦','资源分享','["资源分享","资源","网盘","合集","分享"]'::jsonb,260),
('hot-27','🤖','机器人','["机器人","Bot","TG机器人","自动化","脚本"]'::jsonb,270)
ON CONFLICT (slug) DO NOTHING;
