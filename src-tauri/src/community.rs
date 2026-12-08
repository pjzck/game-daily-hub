use crate::accounts::{Credentials, Game, Meter, Notes, Role, now};
use reqwest::{
    Client, RequestBuilder,
    header::{COOKIE, HeaderValue},
};
use serde_json::{Value, json};
use uuid::Uuid;

const ROLES: &str = "https://api-takumi.mihoyo.com/binding/api/getUserGameRolesByCookie";
const ROLES_BY_STOKEN: &str =
    "https://api-takumi.miyoushe.com/binding/api/getUserGameRolesByStoken";
const GENSHIN_NOTES: &str =
    "https://api-takumi-record.mihoyo.com/game_record/app/genshin/api/dailyNote";
const GENSHIN_WIDGET: &str =
    "https://api-takumi-record.mihoyo.com/game_record/app/genshin/aapi/widget/v2";
const STARRAIL_NOTES: &str = "https://api-takumi-record.mihoyo.com/game_record/app/hkrpg/api/note";
const STARRAIL_WIDGET: &str =
    "https://api-takumi-record.mihoyo.com/game_record/app/hkrpg/aapi/widget";
const TOKEN_EXCHANGE: &str = "https://passport-api.mihoyo.com/account/ma-cn-session/app/exchange";
const DEVICE_FP: &str = "https://public-data-api.mihoyo.com/device-fp/api/getFp";

pub(crate) const BBS_VERSION: &str = "2.119.0";
pub(crate) const BBS_UA_PC: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) miHoYoBBS/2.119.0";
pub(crate) const BBS_UA_MOBILE: &str =
    "Mozilla/5.0 (Linux; Android 12) Mobile miHoYoBBS/2.119.0";
pub(crate) const DEVICE_NAME: &str = "Windows PC";
pub(crate) const DEVICE_MODEL: &str = "Desktop";
const PASSPORT_SDK_VERSION: &str = "2.44.0";
const PASSPORT_DS_SALT: &str = "JwYDpKvLj6MrMqqYU6jTKF17KNO2PXoS";
const K2_SALT: &str = "24cf11fb14a84f0683e7cadf7c788ba2";
pub(crate) const LK2_SALT: &str = "8fb73233f73e200aa1f818b5705d4442";

pub fn validate_credentials(credentials: &Credentials) -> Result<(), String> {
    if credentials.secret.is_empty()
        || credentials.secret.len() > 16_384
        || HeaderValue::from_str(&credentials.secret).is_err()
    {
        return Err("请输入有效的单行米游社 Cookie。".into());
    }
    for value in [&credentials.device_id, &credentials.device_extra] {
        if value.len() > 256 || HeaderValue::from_str(value).is_err() {
            return Err("设备信息格式无效。".into());
        }
    }
    Ok(())
}

pub(crate) fn sensitive(value: &str) -> Result<HeaderValue, String> {
    let mut header = HeaderValue::from_str(value).map_err(|_| "凭据格式无效。")?;
    header.set_sensitive(true);
    Ok(header)
}

pub(crate) fn valid_cookie_value(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 8_192
        && value
            .bytes()
            .all(|ch| ch.is_ascii_graphic() && !matches!(ch, b';' | b',' | b'"'))
}

pub(crate) fn cookie<'a>(credentials: &'a Credentials, name: &str) -> Option<&'a str> {
    credentials.secret.split(';').find_map(|entry| {
        let (key, value) = entry.trim().split_once('=')?;
        (key == name && valid_cookie_value(value)).then_some(value)
    })
}

pub(crate) fn random_alnum(len: usize) -> String {
    const ALPHABET: &[u8; 36] = b"0123456789abcdefghijklmnopqrstuvwxyz";
    let mut out = String::with_capacity(len);
    while out.len() < len {
        for byte in Uuid::new_v4().as_bytes() {
            if out.len() == len {
                break;
            }
            out.push(ALPHABET[usize::from(*byte) % ALPHABET.len()] as char);
        }
    }
    out
}

pub(crate) fn escape_passport_json(raw: &str) -> String {
    let mut escaped = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '<' | '>' | '&' | '=' | '\'' | '\u{2028}' | '\u{2029}' => {
                escaped.push_str(&format!("\\u{:04x}", ch as u32));
            }
            _ => escaped.push(ch),
        }
    }
    escaped
}

pub(crate) fn passport_exchange_ds(body: &str) -> String {
    let timestamp = now();
    let nonce = random_alnum(6);
    let digest = md5::compute(format!(
        "salt={PASSPORT_DS_SALT}&t={timestamp}&r={nonce}&b={body}&q="
    ));
    format!("{timestamp},{nonce},{digest:x}")
}

pub(crate) fn ds1(salt: &str) -> String {
    let timestamp = now();
    let nonce = random_alnum(6);
    let digest = md5::compute(format!("salt={salt}&t={timestamp}&r={nonce}"));
    format!("{timestamp},{nonce},{digest:x}")
}

pub(crate) fn upsert_cookie(secret: &mut String, key: &str, value: &str) {
    let mut entries: Vec<String> = secret
        .split(';')
        .map(str::trim)
        .filter(|entry| !entry.is_empty())
        .map(str::to_owned)
        .collect();
    let replacement = format!("{key}={value}");
    if let Some(existing) = entries
        .iter_mut()
        .find(|entry| entry.split_once('=').is_some_and(|(k, _)| k.trim() == key))
    {
        *existing = replacement;
    } else {
        entries.push(replacement);
    }
    *secret = entries.join("; ");
}

fn signed(salt: &str, body: &str, query: &str) -> String {
    let timestamp = now();
    let random = *Uuid::new_v4().as_bytes();
    let nonce = 100_001 + u32::from(u16::from_be_bytes([random[0], random[1]]));
    let digest = md5::compute(format!(
        "salt={salt}&t={timestamp}&r={nonce}&b={body}&q={query}"
    ));
    format!("{timestamp},{nonce},{digest:x}")
}

pub(crate) fn passport_ds(body: &str, query: &str) -> String {
    signed("xV8v4Qu54lUKrEYFZkJhB8cuOh9Asafs", body, query)
}

fn authorized(
    request: RequestBuilder,
    credentials: &Credentials,
    signed_query: &str,
) -> Result<RequestBuilder, String> {
    // CN request signature and routes are documented by the MIT-licensed genshin.py.
    let mut request = request
        .header(COOKIE, sensitive(&credentials.secret)?)
        .header("user-agent", BBS_UA_PC)
        .header("origin", "https://webstatic.mihoyo.com")
        .header("referer", "https://webstatic.mihoyo.com/")
        .header("x-requested-with", "com.mihoyo.hyperion")
        .header("x-rpc-app_version", BBS_VERSION)
        .header("x-rpc-client_type", "5")
        .header("ds", passport_ds("", signed_query));
    if !credentials.device_id.is_empty() {
        request = request.header("x-rpc-device_id", sensitive(&credentials.device_id)?);
    }
    if !credentials.device_extra.is_empty() {
        request = request.header("x-rpc-device_fp", sensitive(&credentials.device_extra)?);
    }
    Ok(request)
}

pub(crate) async fn response(request: RequestBuilder) -> Result<Value, String> {
    let response = request
        .send()
        .await
        .map_err(|error| crate::progress::describe_reqwest_error("米游社接口", 10, &error))?;
    if !response.status().is_success() {
        return Err(match response.status().as_u16() {
            401 => "米游社登录已失效（HTTP 401），请更新凭据。".into(),
            403 => "米游社限制了查询（HTTP 403），请在官方 App 检查登录与验证状态。".into(),
            429 => "米游社查询频繁（HTTP 429），请稍后刷新。".into(),
            _ => crate::progress::describe_http_status("米游社接口", response.status()),
        });
    }
    response
        .json()
        .await
        .map_err(|error| format!("无法识别米游社 JSON 响应（{error}）。"))
}

pub(crate) fn retcode(payload: &Value) -> Option<i64> {
    payload["retcode"]
        .as_i64()
        .or_else(|| payload["retcode"].as_str()?.parse().ok())
}

pub(crate) fn data(mut payload: Value) -> Result<Value, String> {
    let code = retcode(&payload).ok_or("无法识别米游社响应状态（缺少 retcode）。")?;
    if code != 0 {
        let detail = payload["message"]
            .as_str()
            .map(str::trim)
            .filter(|msg| !msg.is_empty());
        return Err(match code {
            -111 | -100 | -101 | 10001 => "米游社登录已失效，请重新扫码。".into(),
            -3501 => "米游社二维码已过期，请重新生成。".into(),
            -3505 => "米游社扫码已取消或已失效，请重新生成。".into(),
            1034 | 5003 | 10035 | 10041 | -3101 | -3102 => {
                format!("米游社要求安全验证（{code}），请在官方 App 检查登录状态。")
            }
            -10001 => "米游社未接受当前请求（-10001），请检查登录状态。".into(),
            10101 | 10102 => "请在米游社检查角色的数据展示设置。".into(),
            _ => match detail {
                Some(msg) => format!("米游社返回错误（{code}：{msg}）。"),
                None => format!("米游社返回查询失败（{code}），请检查登录状态与展示设置。"),
            },
        });
    }
    let data = payload["data"].take();
    if data.is_null() {
        return Err("米游社未返回数据，请检查角色绑定和展示设置。".into());
    }
    Ok(data)
}

pub(crate) async fn read_data(request: RequestBuilder) -> Result<Value, String> {
    data(response(request).await?)
}

pub(crate) async fn battle_data(
    client: &Client,
    credentials: &Credentials,
    role: &Role,
    path: &str,
    params: &[(&str, &str)],
) -> Result<Value, String> {
    let mut query = vec![
        ("role_id", role.uid.as_str()),
        ("server", role.server.as_str()),
    ];
    query.extend_from_slice(params);
    query.sort_unstable();
    let signed_query = query
        .iter()
        .map(|(key, value)| format!("{key}={value}"))
        .collect::<Vec<_>>()
        .join("&");
    let url = format!("https://api-takumi-record.mihoyo.com/game_record/app/{path}");
    read_data(authorized(
        client.get(url).query(&query),
        credentials,
        &signed_query,
    )?)
    .await
}

pub(crate) fn text(value: &Value) -> Option<String> {
    value
        .as_str()
        .map(str::to_owned)
        .or_else(|| value.as_u64().map(|value| value.to_string()))
}

pub(crate) fn number(value: &Value) -> Option<u64> {
    value.as_u64().or_else(|| value.as_str()?.parse().ok())
}

pub(crate) async fn fetch_device_fp(client: &Client, device_id: &str) -> Option<String> {
    let seed = Uuid::new_v4().simple().to_string();
    let seed_time = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    let request = client.post(DEVICE_FP).json(&json!({
        "seed_id": &seed[..16],
        "device_id": device_id.to_lowercase(),
        "platform": "5",
        "seed_time": seed_time.to_string(),
        "device_fp": &seed[16..29],
        "app_name": "account_cn",
        "ext_fields": json!({
            "userAgent": BBS_UA_PC,
            "browserLanguage": "zh-CN",
            "browserPlat": "Win32",
            "isTouchSupported": false,
            "maxTouchPoints": 0,
        }).to_string(),
    }));
    let data = read_data(request).await.ok()?;
    data["device_fp"]
        .as_str()
        .filter(|value| value.len() <= 256 && valid_cookie_value(value))
        .map(str::to_owned)
}

async fn exchange_token(
    client: &Client,
    credentials: &Credentials,
    stoken: &str,
    mid: &str,
    dst_token_type: u8,
) -> Result<String, String> {
    let raw_body = json!({
        "dst_token_type": dst_token_type,
        "src_token": {
            "token": stoken,
            "token_type": 1,
        },
        "mid": mid,
    })
    .to_string();
    let body = escape_passport_json(&raw_body);
    let mut request = client
        .post(TOKEN_EXCHANGE)
        .header("accept", "application/json")
        .header("content-type", "application/json")
        .header("ds", passport_exchange_ds(&body))
        .header("user-agent", BBS_UA_MOBILE)
        .header("x-rpc-app_version", BBS_VERSION)
        .header("x-rpc-client_type", "2")
        .header("x-rpc-app_id", "bll8iq97cem8")
        .header("x-rpc-game_biz", "bbs_cn")
        .header("x-rpc-sys_version", "12")
        .header("x-rpc-sdk_version", PASSPORT_SDK_VERSION)
        .header("x-rpc-account_version", PASSPORT_SDK_VERSION)
        .header("x-rpc-lifecycle_id", Uuid::new_v4().to_string())
        .header("x-rpc-device_id", sensitive(&credentials.device_id)?)
        .header("x-rpc-device_name", DEVICE_NAME)
        .header("x-rpc-device_model", DEVICE_MODEL);
    if !credentials.device_extra.is_empty() {
        request = request.header("x-rpc-device_fp", sensitive(&credentials.device_extra)?);
    }
    let data = read_data(request.body(body)).await?;
    data["token"]["token"]
        .as_str()
        .filter(|value| valid_cookie_value(value))
        .map(str::to_owned)
        .ok_or_else(|| "米游社换票响应缺少有效凭据。".into())
}

/// Complete the Passport V2 session tokens and device fingerprint for an App login.
pub(crate) async fn prepare_session(
    client: &Client,
    credentials: &mut Credentials,
) -> Result<(), String> {
    if credentials.device_id.is_empty() {
        credentials.device_id = Uuid::new_v4().to_string();
    }
    if credentials.device_extra.is_empty() {
        if let Some(fp) = fetch_device_fp(client, &credentials.device_id).await {
            credentials.device_extra = fp;
        }
    }
    let stoken = cookie(credentials, "stoken")
        .or_else(|| cookie(credentials, "stoken_v2"))
        .map(str::to_owned);
    let mid = cookie(credentials, "mid")
        .or_else(|| cookie(credentials, "account_mid_v2"))
        .or_else(|| cookie(credentials, "ltmid_v2"))
        .map(str::to_owned);
    let uid = cookie(credentials, "stuid")
        .or_else(|| cookie(credentials, "account_id_v2"))
        .or_else(|| cookie(credentials, "ltuid_v2"))
        .map(str::to_owned);
    let (Some(stoken), Some(mid), Some(uid)) = (stoken, mid, uid) else {
        return Ok(());
    };

    let need_ltoken =
        cookie(credentials, "ltoken").is_none() && cookie(credentials, "ltoken_v2").is_none();
    let need_cookie_token = cookie(credentials, "cookie_token").is_none()
        && cookie(credentials, "cookie_token_v2").is_none();

    let mut errors = Vec::new();
    let mut succeeded = 0usize;

    if need_ltoken {
        match exchange_token(client, credentials, &stoken, &mid, 2).await {
            Ok(token) => {
                upsert_cookie(&mut credentials.secret, "ltoken_v2", &token);
                upsert_cookie(&mut credentials.secret, "ltuid_v2", &uid);
                upsert_cookie(&mut credentials.secret, "ltmid_v2", &mid);
                succeeded += 1;
            }
            Err(error) => errors.push(format!("LToken: {error}")),
        }
    }
    if need_cookie_token {
        match exchange_token(client, credentials, &stoken, &mid, 4).await {
            Ok(token) => {
                upsert_cookie(&mut credentials.secret, "cookie_token_v2", &token);
                upsert_cookie(&mut credentials.secret, "account_id_v2", &uid);
                upsert_cookie(&mut credentials.secret, "account_mid_v2", &mid);
                succeeded += 1;
            }
            Err(error) => errors.push(format!("CookieToken: {error}")),
        }
    }

    if (need_ltoken || need_cookie_token) && succeeded == 0 && !errors.is_empty() {
        return Err(errors.join("；"));
    }
    Ok(())
}

fn meter(current: &Value, maximum: &Value) -> Option<Meter> {
    let maximum = u32::try_from(number(maximum)?).ok()?;
    if maximum == 0 {
        return None;
    }
    Some(Meter {
        current: number(current)?.try_into().ok()?,
        maximum,
    })
}

fn role(value: &Value) -> Option<Role> {
    let game = match value["game_biz"].as_str()? {
        "hk4e_cn" => Game::Genshin,
        "hkrpg_cn" => Game::Starrail,
        _ => return None,
    };
    let uid = text(&value["game_uid"]).filter(|value| !value.is_empty())?;
    let server = text(&value["region"]).filter(|value| !value.is_empty())?;
    Some(Role {
        game,
        name: text(&value["nickname"])
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| uid.clone()),
        server_name: text(&value["region_name"])
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| server.clone()),
        level: number(&value["level"]).and_then(|level| level.try_into().ok()),
        uid,
        server,
    })
}

pub async fn roles(client: &Client, credentials: &Credentials) -> Result<Vec<Role>, String> {
    let stoken = cookie(credentials, "stoken").or_else(|| cookie(credentials, "stoken_v2"));
    let mid = cookie(credentials, "mid")
        .or_else(|| cookie(credentials, "account_mid_v2"))
        .or_else(|| cookie(credentials, "ltmid_v2"));
    let uid = cookie(credentials, "stuid")
        .or_else(|| cookie(credentials, "account_id_v2"))
        .or_else(|| cookie(credentials, "ltuid_v2"));
    let has_web_cookie = cookie(credentials, "ltoken").is_some()
        || cookie(credentials, "ltoken_v2").is_some()
        || cookie(credentials, "cookie_token").is_some()
        || cookie(credentials, "cookie_token_v2").is_some();

    let data = if let (Some(stoken), Some(mid), Some(uid)) = (stoken, mid, uid) {
        let mut request = client
            .get(ROLES_BY_STOKEN)
            .header(COOKIE, sensitive(&format!("stuid={uid}; stoken={stoken}; mid={mid}"))?)
            .header("user-agent", BBS_UA_PC)
            .header("x-rpc-app_version", BBS_VERSION)
            .header("x-rpc-client_type", "2")
            .header("x-requested-with", "com.mihoyo.hyperion")
            .header("referer", "https://webstatic.mihoyo.com")
            .header("ds", ds1(K2_SALT));
        if !credentials.device_id.is_empty() {
            request = request.header("x-rpc-device_id", sensitive(&credentials.device_id)?);
        }
        if !credentials.device_extra.is_empty() {
            request = request.header("x-rpc-device_fp", sensitive(&credentials.device_extra)?);
        }
        match read_data(request).await {
            Ok(data) => data,
            Err(error) if has_web_cookie => {
                match read_data(authorized(client.get(ROLES), credentials, "")?).await {
                    Ok(data) => data,
                    Err(_) => return Err(error),
                }
            }
            Err(error) => return Err(error),
        }
    } else {
        read_data(authorized(client.get(ROLES), credentials, "")?).await?
    };

    let entries = data["list"]
        .as_array()
        .ok_or("无法识别米游社返回的角色列表。")?;
    Ok(entries.iter().filter_map(role).collect())
}

pub async fn notes(
    client: &Client,
    credentials: &Credentials,
    role: &Role,
    single_role: bool,
) -> Result<Notes, String> {
    let url = match role.game {
        Game::Genshin => GENSHIN_NOTES,
        Game::Starrail => STARRAIL_NOTES,
        _ => return Err("该角色暂未接入米游社便笺。".into()),
    };
    let query = [
        ("role_id", role.uid.as_str()),
        ("server", role.server.as_str()),
    ];
    let signed_query = format!("role_id={}&server={}", role.uid, role.server);
    // Widgets use the App session issued by QR login and select a role server-side.
    // When several roles exist, the role-specific endpoints use explicit UID and server.
    let use_widget = single_role
        && cookie(credentials, "stoken").is_some_and(|value| value.starts_with("v2_"))
        && cookie(credentials, "mid").is_some();
    let data = if use_widget && role.game == Game::Genshin {
        read_data(authorized(client.get(GENSHIN_WIDGET), credentials, "")?).await?
    } else if use_widget {
        let request = client
            .get(STARRAIL_WIDGET)
            .header(COOKIE, sensitive(&credentials.secret)?)
            .header("referer", "https://app.mihoyo.com")
            .header("accept-language", "zh-CN")
            .header(
                "user-agent",
                "WidgetExtension/231 CFNetwork/1390 Darwin/22.0.0",
            )
            .header("x-rpc-app_version", "2.63.1")
            .header("x-rpc-client_type", "2")
            .header("x-rpc-channel", "appstore")
            .header("ds", signed("t0qEgfub6cvueAPgR5m9aQWWVciEer7v", "", ""));
        read_data(request).await?
    } else {
        let (tool_version, page) = if role.game == Game::Genshin {
            ("v4.2.2-ys", "v4.2.2-ys_#/ys/daily")
        } else {
            ("v4.51.1", "v4.51.1_#/rpg")
        };
        let request = client
            .get(url)
            .query(&query)
            .header("x-rpc-tool_version", tool_version)
            .header("x-rpc-page", page);
        read_data(authorized(request, credentials, &signed_query)?).await?
    };
    if text(&data["role_id"])
        .or_else(|| text(&data["game_uid"]))
        .filter(|uid| !uid.is_empty())
        .is_some_and(|uid| uid != role.uid)
    {
        return Err("米游社返回的便笺角色与账号不一致。".into());
    }
    let (stamina, activity, recovery) = if role.game == Game::Genshin {
        (
            meter(&data["current_resin"], &data["max_resin"]),
            meter(
                &data["daily_task"]["finished_num"],
                &data["daily_task"]["total_num"],
            )
            .or_else(|| meter(&data["finished_task_num"], &data["total_task_num"])),
            number(&data["resin_recovery_time"]),
        )
    } else {
        (
            meter(&data["current_stamina"], &data["max_stamina"]),
            meter(&data["current_train_score"], &data["max_train_score"])
                .or_else(|| meter(&data["current_training_score"], &data["max_training_score"])),
            number(&data["stamina_recover_time"]),
        )
    };
    let stamina = stamina.ok_or("角色资料已更新，米游社未返回可识别的体力字段。")?;
    let genshin = role.game == Game::Genshin;
    let assignments = if genshin {
        meter(&data["current_expedition_num"], &data["max_expedition_num"])
    } else {
        let accepted = data
            .get("accepted_expedition_num")
            .unwrap_or(&data["accepted_epedition_num"]);
        meter(accepted, &data["total_expedition_num"])
    };
    let assignments_ready = assignments.as_ref().and_then(|slots| {
        let mut ongoing = 0;
        let mut finished = 0;
        for assignment in data["expeditions"].as_array()? {
            match assignment["status"].as_str() {
                Some("Ongoing") => ongoing += 1,
                Some("Finished") => finished += 1,
                _ => {}
            }
        }
        (ongoing + finished == slots.current).then_some(finished)
    });
    Ok(Notes {
        stamina: Some(stamina),
        activity,
        full_at: recovery
            .filter(|seconds| *seconds <= 604_800)
            .map(|seconds| now() + seconds),
        assignments,
        assignments_ready,
        home_coin: meter(&data["current_home_coin"], &data["max_home_coin"]),
        reserve_stamina: number(&data["current_reserve_stamina"])
            .and_then(|value| value.try_into().ok()),
        reserve_full: data["is_reserve_stamina_full"].as_bool(),
        weekly_activity: meter(
            &data["week_active_progress"]["progress_current"],
            &data["week_active_progress"]["progress_total"],
        ),
        simulated_universe: meter(&data["current_rogue_score"], &data["max_rogue_score"]),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn passport_exchange_escaping_and_ds_format() {
        assert_eq!(
            escape_passport_json(r#"{"a":"x<y>z&1=2'3"}"#),
            r#"{"a":"x\u003cy\u003ez\u00261\u003d2\u00273"}"#
        );
        let ds = passport_exchange_ds("{}");
        let parts: Vec<_> = ds.split(',').collect();
        assert_eq!(parts.len(), 3);
        assert!(parts[0].chars().all(|ch| ch.is_ascii_digit()));
        assert_eq!(parts[1].len(), 6);
        assert!(parts[1].chars().all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit()));
        assert_eq!(parts[2].len(), 32);
        assert!(parts[2].chars().all(|ch| ch.is_ascii_hexdigit()));
    }

    #[test]
    fn upsert_cookie_replaces_without_duplicating() {
        let mut secret = "stoken=v2_old; mid=m1; stuid=100".to_owned();
        upsert_cookie(&mut secret, "ltoken_v2", "v2_lt");
        assert_eq!(secret, "stoken=v2_old; mid=m1; stuid=100; ltoken_v2=v2_lt");
        upsert_cookie(&mut secret, "ltoken_v2", "v2_lt_new");
        assert_eq!(
            secret,
            "stoken=v2_old; mid=m1; stuid=100; ltoken_v2=v2_lt_new"
        );
    }
}
