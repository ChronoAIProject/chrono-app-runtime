//! Each invocation owns just one synthetic database, including cleanup on errors.
use mongodb::{bson::oid::ObjectId, Client, Database};
use std::error::Error;

type Result<T> = std::result::Result<T, Box<dyn Error + Send + Sync>>;

pub async fn isolated(run: impl AsyncFnOnce(&Database) -> Result<()>) -> Result<()> {
    let client = Client::with_uri_str(std::env::var("TEST_MONGODB_URI")?).await?;
    let db = client.database(&format!("rt_example_{}", ObjectId::new()));
    let result = run(&db).await;
    let cleanup = db.drop().await;
    result?;
    cleanup?;
    Ok(())
}
