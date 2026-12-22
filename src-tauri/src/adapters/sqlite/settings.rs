//! 本机偏好。只存放位置和显示选项，不得保存凭据。

use rusqlite::{OptionalExtension, params};
use serde::Serialize;
use serde::de::DeserializeOwned;

use super::{ProjectStore, StoreError, StoreResult};

impl ProjectStore {
    pub async fn setting<T: DeserializeOwned>(&self, key: &'static str) -> StoreResult<Option<T>> {
        let text: Option<String> = self
            .read(move |tx| {
                Ok(tx
                    .query_row(
                        "SELECT value_json FROM settings WHERE key = ?1",
                        [key],
                        |row| row.get(0),
                    )
                    .optional()?)
            })
            .await?;
        text.map(|text| serde_json::from_str(&text).map_err(|_| StoreError::Corrupt("设置")))
            .transpose()
    }

    /// 写入一项设置。`None` 表示恢复默认。
    pub async fn put_setting<T: Serialize>(
        &self,
        key: &'static str,
        value: Option<&T>,
    ) -> StoreResult<()> {
        let text = value.map(|value| serde_json::to_string(value).expect("设置总能序列化"));
        self.write(move |tx| {
            match text {
                Some(text) => tx.execute(
                    "INSERT INTO settings (key, value_json) VALUES (?1, ?2)
                     ON CONFLICT(key) DO UPDATE SET value_json = excluded.value_json",
                    params![key, text],
                )?,
                None => tx.execute("DELETE FROM settings WHERE key = ?1", [key])?,
            };
            Ok(())
        })
        .await
    }
}
