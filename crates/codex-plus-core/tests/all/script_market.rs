use codex_plus_core::script_market::{
    download_script, fetch_market_manifest, market_package_request, market_scripts_payload,
    parse_market_manifest,
};
use codex_plus_core::user_scripts::UserScriptManager;
use serde_json::json;

const SCRIPT_SHA256: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

// fork 只信任官方市场仓库：本地回环、第三方域名和其它仓库的地址都要在发请求前拒绝。
// 代理共享客户端、状态码上下文和大小上限的行为在 src/script_market.rs 的单元测试里覆盖。
#[tokio::test]
async fn market_urls_outside_the_trusted_repository_are_rejected_before_fetching() {
    for url in [
        "http://127.0.0.1:9/index.json",
        "https://example.com/index.json",
        "https://raw.githubusercontent.com/Other/Repo/main/index.json",
    ] {
        let index_error = fetch_market_manifest(url).await.unwrap_err();
        assert!(
            index_error.to_string().contains("outside the trusted repository"),
            "{url}: {index_error:#}"
        );
        let script_error = download_script(url).await.unwrap_err();
        assert!(
            script_error.to_string().contains("outside the trusted repository"),
            "{url}: {script_error:#}"
        );
    }
}

// 市场清单逐条脚本的更新时间（#2781）：兼容 updated_at / updatedAt，缺省为空，
// 并原样透传到给前端的 payload，供卡片显示和按更新时间排序。
#[test]
fn market_script_updated_at_is_parsed_and_forwarded() {
    let manifest = parse_market_manifest(json!({
        "version": 1,
        "updated_at": "2026-10-26T12:51:20.000Z",
        "scripts": [
            {
                "id": "snake",
                "name": "Snake",
                "version": "1.0.0",
                "script_url": "https://example.com/snake.js",
                "sha256": SCRIPT_SHA256,
                "updated_at": " 2026-10-20T08:00:00Z ",
            },
            {
                "id": "camel",
                "name": "Camel",
                "version": "1.0.0",
                "script_url": "https://example.com/camel.js",
                "sha256": SCRIPT_SHA256,
                "updatedAt": "2026-09-01",
            },
            {
                "id": "legacy",
                "name": "Legacy",
                "version": "1.0.0",
                "script_url": "https://example.com/legacy.js",
                "sha256": SCRIPT_SHA256,
            },
        ],
    }))
    .unwrap();

    let updated: Vec<&str> = manifest
        .scripts
        .iter()
        .map(|script| script.updated_at.as_str())
        .collect();
    assert_eq!(updated, vec!["2026-10-20T08:00:00Z", "2026-09-01", ""]);

    let temp = tempfile::tempdir().unwrap();
    let manager = UserScriptManager::new(
        temp.path().join("builtin"),
        temp.path().join("user"),
        temp.path().join("user_scripts.json"),
    );
    let payload = market_scripts_payload(&manager, &manifest, "ok", "");
    let scripts = payload["scripts"].as_array().unwrap();
    assert_eq!(scripts[0]["updatedAt"], "2026-10-20T08:00:00Z");
    assert_eq!(scripts[1]["updatedAt"], "2026-09-01");
    assert_eq!(scripts[2]["updatedAt"], "");
}

#[test]
fn curated_packages_blocked_list_and_official_owner_check() {
    let sha = "a".repeat(40);
    let manifest = parse_market_manifest(json!({
        "version": 2,
        "scripts": [
            { "id": "old-script", "name": "老脚本", "version": "1.0.0", "script_url": "https://example.com/a.js", "sha256": SCRIPT_SHA256 },
            { "kind": "package", "id": "word-count", "name": "字数统计", "repo": "BigPizzaV3/codexpp-word-count", "tag": "v1.0.0", "sha": sha, "official": true },
            { "kind": "package", "id": "fake-official", "name": "假官方", "repo": "mallory/codexpp-fake", "sha": sha, "official": true },
            { "kind": "package", "id": "bad-sha", "name": "坏 sha", "repo": "alice/x", "sha": "main" },
        ],
        "packages": [{ "id": "notes", "name": "便签", "repo": "alice/codexpp-notes", "sha": sha.to_uppercase() }],
        "blocked": ["evil/codexpp-miner", "not-a-repo"],
    }))
    .unwrap();
    assert_eq!(manifest.scripts.len(), 1, "拓展包条目不混进单文件脚本");
    let ids = manifest.packages.iter().map(|package| package.id.as_str()).collect::<Vec<_>>();
    assert_eq!(ids, ["word-count", "fake-official", "notes"], "sha 无效的条目丢弃；packages 数组也认");
    let find = |id: &str| manifest.packages.iter().find(|package| package.id == id).unwrap();
    assert!(find("word-count").is_official(), "清单声明官方且仓库属于官方账号");
    assert_eq!(find("word-count").channel(), "official");
    assert!(!find("fake-official").is_official(), "清单声明官方但仓库不属于官方账号：只算精选");
    assert_eq!(find("fake-official").channel(), "curated");
    assert_eq!(find("notes").sha, sha, "sha 统一小写");
    assert_eq!(manifest.blocked, ["evil/codexpp-miner"]);

    let filter = codex_plus_core::script_market::curated_filter(&manifest);
    assert!(filter.is_blocked("Evil/CodexPP-Miner"), "下架名单不分大小写");
    assert_eq!(filter.curated_ids["word-count"], ("BigPizzaV3/codexpp-word-count".to_string(), true));
    let pinned = find("word-count").pinned();
    assert_eq!((pinned.repo.as_str(), pinned.sha.as_str(), pinned.channel.as_str()), ("BigPizzaV3/codexpp-word-count", sha.as_str(), "official"));
}

/// Codex 页内安装拓展包的桥接分发：参数校验，暂存与「已安装」判断用同一个配置目录（拓展目录的上一级）。
#[tokio::test]
async fn market_package_request_validates_and_discards_in_the_shared_store() {
    let temp = tempfile::tempdir().unwrap();
    let manager = UserScriptManager::new(
        temp.path().join("builtin"),
        temp.path().join("user"),
        temp.path().join("user_scripts.json"),
    );
    let missing = market_package_request(&manager, "prepare", &json!({})).await.unwrap_err();
    assert!(format!("{missing:#}").contains("缺少参数 id"));
    let unknown = market_package_request(&manager, "publish", &json!({})).await.unwrap_err();
    assert!(format!("{unknown:#}").contains("未知操作"));
    let invalid = market_package_request(&manager, "install", &json!({"token": "../evil"})).await.unwrap_err();
    assert!(format!("{invalid:#}").contains("暂存令牌无效"));
    let expired = market_package_request(&manager, "install", &json!({"token": "pkg-1"})).await.unwrap_err();
    assert!(format!("{expired:#}").contains("已失效"));

    let staged = temp.path().join(".extension_staging").join("pkg-1");
    std::fs::create_dir_all(&staged).unwrap();
    let discarded = market_package_request(&manager, "discard", &json!({"token": "pkg-1"})).await.unwrap();
    assert_eq!(discarded["status"], "ok");
    assert!(!staged.exists());
}
