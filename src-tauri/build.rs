fn main() {
    let commands = &[
        "list_accounts",
        "get_battle_records",
        "get_characters",
        "get_starrail_character",
        "update_account_card",
        "save_manual_account",
        "remove_account",
        "connect_accounts",
        "refresh_accounts",
        "refresh_account",
        "start_miyoushe_login",
        "poll_miyoushe_login",
        "finish_miyoushe_login",
        "cancel_miyoushe_login",
        "list_mumu_instances",
        "start_mumu_instance",
        "list_automation_tools",
        "launch_automation_tool",
        "choose_launch_path",
        "reset_launch_path",
        "check_game_update",
        "open_game_launcher",
        "fetch_reminders",
        "list_gacha",
        "import_gacha",
        "sync_genshin_wishes",
        "sync_starrail_warps",
        "gacha_page",
    ];
    tauri_build::try_build(
        tauri_build::Attributes::new()
            .app_manifest(tauri_build::AppManifest::new().commands(commands)),
    )
    .expect("could not build Tauri application metadata");
}
