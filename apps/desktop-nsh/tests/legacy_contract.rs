use moontv_native::{api, api_transport};
#[test]
fn fixed_password_and_unconfigured_instance() {
    let Ok(base) = std::env::var("MOONTV_LEGACY_BASE") else {
        return;
    };
    assert_eq!(
        url::Url::parse(&base).unwrap().host_str(),
        Some("127.0.0.1")
    );
    let password = std::env::var("MOONTV_LEGACY_PASSWORD").unwrap();
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            assert_eq!(
                api::server_config(&base).await.unwrap()["StorageType"],
                "localstorage"
            );
            if password.is_empty() {
                assert!(matches!(
                    api::authenticate(&base, "", "").await,
                    Err(api::ApiError::Unsupported(_))
                ));
            } else {
                assert!(matches!(
                    api::authenticate(&base, "", "wrong-fixture-password").await,
                    Err(api::ApiError::Unauthorized)
                ));
                let owner = api::login(&base, "", &password).await.unwrap();
                assert_eq!(owner.storage, "localstorage");
                assert!(!owner.token.is_empty());
                assert!(!api_transport::sync_supported());
            }
        });
}
