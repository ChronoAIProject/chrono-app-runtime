use chrono_kameo_es::StoreResult;

// Keep the synchronous writer in service until the dedicated broker is ready.
// Never downgrade TLS to make a managed instance work with a URL-only API.
pub fn broker(url: Option<&str>, private_ca: bool) -> StoreResult<redis::Client> {
    let url = url.ok_or("missing Redis URL, keep synchronous writes")?;
    if private_ca {
        return Err("RedisStream v0.7 requires URL trust, keep synchronous writes".into());
    }
    let client = redis::Client::open(url).map_err(|_| "invalid broker address")?;
    if matches!(
        client.get_connection_info().addr(),
        redis::ConnectionAddr::TcpTls { insecure: true, .. }
    ) {
        return Err("TLS verification required".into());
    }
    Ok(client)
}

pub async fn preflight(conn: &mut redis::aio::MultiplexedConnection) -> StoreResult<()> {
    let settings: std::collections::HashMap<String, String> = redis::cmd("CONFIG")
        .arg("GET")
        .arg("appendonly")
        .arg("maxmemory-policy")
        .query_async(conn)
        .await?;
    if settings.get("appendonly").map(String::as_str) != Some("yes")
        || settings.get("maxmemory-policy").map(String::as_str) != Some("noeviction")
    {
        return Err("unverified persistence or eviction, keep synchronous writes".into());
    }
    let (local, _): (u64, u64) = redis::cmd("WAITAOF")
        .arg(1)
        .arg(0)
        .arg(1000)
        .query_async(conn)
        .await?;
    if local != 1 {
        return Err("unconfirmed local persistence".into());
    }
    Ok(())
}
