// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! Sign-ins with the settings of the known providers. Each document is the one that the provider published on
//! 23 December 2026, with its addresses changed to the provider on loopback (`{at}`) and nothing else. The tokens are
//! made here, in the form that each provider's page describes: nobody signed in at the real ones.

use super::*;

/// The path of a tenant that is not real.
pub const ONE_TENANT: &str = "/11111111-2222-3333-4444-555555555555/v2.0";

/// <https://accounts.google.com/.well-known/openid-configuration>
const GOOGLE: &str = r#"{"issuer":"{at}","authorization_endpoint":"{at}/authorize","device_authorization_endpoint":"{at}/device/code","token_endpoint":"{at}/token","userinfo_endpoint":"{at}/userinfo","revocation_endpoint":"{at}/revoke","jwks_uri":"{at}/jwks","response_types_supported":["code","token","id_token","code token","code id_token","token id_token","code token id_token","none"],"response_modes_supported":["query","fragment","form_post"],"subject_types_supported":["public"],"id_token_signing_alg_values_supported":["RS256"],"scopes_supported":["openid","email","profile"],"token_endpoint_auth_methods_supported":["client_secret_post","client_secret_basic"],"claims_supported":["aud","email","email_verified","exp","family_name","given_name","iat","iss","name","picture","sub"],"code_challenge_methods_supported":["plain","S256"],"grant_types_supported":["authorization_code","refresh_token","urn:ietf:params:oauth:grant-type:device_code","urn:ietf:params:oauth:grant-type:jwt-bearer"],"authorization_response_iss_parameter_supported":true}"#;

/// <https://gitlab.com/.well-known/openid-configuration>
const GITLAB: &str = r#"{"issuer":"{at}","authorization_endpoint":"{at}/authorize","token_endpoint":"{at}/token","revocation_endpoint":"{at}/revoke","introspection_endpoint":"{at}/introspect","userinfo_endpoint":"{at}/userinfo","jwks_uri":"{at}/jwks","scopes_supported":["api","read_api","read_user","create_runner","manage_runner","k8s_proxy","self_rotate","mcp","mcp_orbit","read_repository","write_repository","read_registry","write_registry","read_virtual_registry","write_virtual_registry","read_observability","write_observability","ai_features","sudo","admin_mode","read_service_ping","openid","profile","email","ai_workflows","user:*"],"response_types_supported":["code"],"response_modes_supported":["query","fragment","form_post"],"grant_types_supported":["authorization_code","client_credentials","device_code","refresh_token"],"token_endpoint_auth_methods_supported":["client_secret_basic","client_secret_post"],"subject_types_supported":["public"],"id_token_signing_alg_values_supported":["RS256"],"claim_types_supported":["normal"],"claims_supported":["iss","sub","aud","exp","iat","sub_legacy","name","nickname","preferred_username","given_name","family_name","email","email_verified","website","profile","picture","groups","groups_direct","https://gitlab.org/claims/groups/owner","https://gitlab.org/claims/groups/maintainer","https://gitlab.org/claims/groups/developer","project_path","ci_config_ref_uri","ref_path","sha","environment","jti"],"code_challenge_methods_supported":["plain","S256"]}"#;

/// <https://login.microsoftonline.com/common/v2.0/.well-known/openid-configuration>: `organizations` differs only in
/// the addresses. The document of one tenant has its id in place of `{tenantid}`.
const ENTRA: &str = r#"{"token_endpoint":"{at}/token","token_endpoint_auth_methods_supported":["client_secret_post","private_key_jwt","client_secret_basic","self_signed_tls_client_auth"],"jwks_uri":"{at}/jwks","response_modes_supported":["query","fragment","form_post"],"subject_types_supported":["pairwise"],"id_token_signing_alg_values_supported":["RS256"],"response_types_supported":["code","id_token","code id_token","id_token token"],"scopes_supported":["openid","profile","email","offline_access"],"issuer":"{at}/{tenantid}/v2.0","request_uri_parameter_supported":false,"userinfo_endpoint":"{at}/userinfo","authorization_endpoint":"{at}/authorize","device_authorization_endpoint":"{at}/devicecode","http_logout_supported":true,"frontchannel_logout_supported":true,"end_session_endpoint":"{at}/logout","claims_supported":["sub","iss","cloud_instance_name","cloud_instance_host_name","cloud_graph_host_name","msgraph_host","aud","exp","iat","auth_time","acr","nonce","preferred_username","name","tid","ver","at_hash","c_hash","email"],"kerberos_endpoint":"{at}/kerberos","mtls_endpoint_aliases":{"token_endpoint":"{at}/mtls/token"},"tls_client_certificate_bound_access_tokens":true,"tenant_region_scope":null,"cloud_instance_name":"microsoftonline.com","cloud_graph_host_name":"graph.windows.net","msgraph_host":"graph.microsoft.com","rbac_url":"https://pas.windows.net"}"#;

/// The issuer claim that the provider writes by itself.
pub const ISS: &str = r#""iss":"{at}""#;

/// A provider with this document.
pub fn provider(document: &'static str, scope: &'static str) -> Provider {
    let provider = Provider::new();
    provider.set(|b| (b.documents, b.scope) = (Some((200, document.to_string())), scope));
    provider
}

/// Connects with the settings of `app`, whose real host `host` is on loopback here.
pub fn connect(provider: &Provider, app: App, host: &str) -> Result<SignIn, Error> {
    let issuer = app.issuer.replace(host, &provider.inside.issuer);
    assert_ne!(issuer, app.issuer);
    SignIn::connect(App { issuer, ..app }, certificates::roots(1), NOW)
}

/// A whole sign-in with these claims in place of the provider's own issuer: the issuer and the subject to store.
fn person(provider: &Provider, sign_in: &SignIn, claims: &'static str) -> Result<(String, String), Error> {
    provider.set(|b| b.claims = (ISS, claims));
    let (address, cookie) = started(sign_in, &[], NOW);
    let back = provider.agree(&address);
    let named = sign_in.flow.document.iss_parameter.then(|| {
        format!("&iss={}", provider.inside.issuer.replace(':', "%3A").replace('/', "%2F"))
    });
    let person = sign_in.finish(&request(Some(&(back + &named.unwrap_or_default())), &[&cookie]), b"", NOW)?;
    Ok((person.id.issuer().to_string(), person.id.subject().to_string()))
}

const WRONG: Error = Error::IdToken(Failure::Issuer);

#[test]
fn google_goes_by_two_names_and_a_person_has_one_account() {
    let google = provider(GOOGLE, "openid email profile");
    let sign_in = connect(&google, App::google(CLIENT, SECRET, BACK), "https://accounts.google.com").unwrap();
    let account = Ok((google.inside.issuer.clone(), "24400320".to_string()));
    assert_eq!(person(&google, &sign_in, ISS), account);
    assert_eq!(person(&google, &sign_in, r#""iss":"accounts.google.com""#), account);
    for other in [r#""iss":"google.com""#, r#""iss":"http://accounts.google.com""#, r#""iss":"accounts.google.com.example""#] {
        assert_eq!(person(&google, &sign_in, other), Err(WRONG), "{other}");
    }
}

#[test]
fn gitlab_is_its_address_and_nothing_else() {
    let gitlab = provider(GITLAB, "openid profile email");
    let sign_in = connect(&gitlab, App::gitlab("https://gitlab.com", CLIENT, SECRET, BACK), "https://gitlab.com").unwrap();
    assert_eq!(person(&gitlab, &sign_in, ISS), Ok((gitlab.inside.issuer.clone(), "24400320".to_string())));
    assert_eq!(person(&gitlab, &sign_in, r#""iss":"https://gitlab.com""#), Err(WRONG));
    // A GitLab on your own server.
    assert_eq!(App::gitlab("https://git.example.com", CLIENT, SECRET, BACK).issuer, "https://git.example.com");
}

const MICROSOFT: &str = "https://login.microsoftonline.com";
/// Two people with the same subject: only the tenant tells them apart.
const ADA: &str = r#""tid":"11111111-2222-3333-4444-555555555555","iss":"{at}/11111111-2222-3333-4444-555555555555/v2.0""#;
const EVE: &str = r#""tid":"66666666-7777-8888-9999-000000000000","iss":"{at}/66666666-7777-8888-9999-000000000000/v2.0""#;

#[test]
fn entra_with_one_tenant_takes_its_people_only() {
    let entra = provider(ENTRA, "openid profile email");
    let app = App::entra(Tenant::One("11111111-2222-3333-4444-555555555555"), CLIENT, SECRET, BACK);
    // The document has to be about this tenant.
    assert_eq!(connect(&entra, app.clone(), MICROSOFT).err(), Some(Error::Discovery(discovery::Refused::Issuer)));
    let of_the_tenant = ENTRA.replace("{tenantid}", "11111111-2222-3333-4444-555555555555");
    entra.set(|b| b.documents = Some((200, of_the_tenant)));
    let sign_in = connect(&entra, app, MICROSOFT).unwrap();
    let issuer = format!("{}{ONE_TENANT}", entra.inside.issuer);
    assert_eq!(person(&entra, &sign_in, ADA), Ok((issuer, "24400320".to_string())));
    assert_eq!(person(&entra, &sign_in, EVE), Err(WRONG));
}

#[test]
fn entra_with_many_tenants_gives_each_person_the_issuer_of_their_own() {
    for tenants in [Tenant::AnyOrganization, Tenant::Anyone] {
        let entra = provider(ENTRA, "openid profile email");
        entra.set(|b| b.key_members = r#""issuer":"{at}/{tenantid}/v2.0","#);
        let sign_in = connect(&entra, App::entra(tenants, CLIENT, SECRET, BACK), MICROSOFT).unwrap();
        let at = |tenant: &str| Ok((format!("{}/{tenant}/v2.0", entra.inside.issuer), "24400320".to_string()));
        assert_eq!(person(&entra, &sign_in, ADA), at("11111111-2222-3333-4444-555555555555"));
        assert_eq!(person(&entra, &sign_in, EVE), at("66666666-7777-8888-9999-000000000000"));
        // The two places that name the tenant differ, one is missing, it is no tenant, or another host.
        for claims in [
            r#""tid":"66666666-7777-8888-9999-000000000000","iss":"{at}/11111111-2222-3333-4444-555555555555/v2.0""#,
            r#""iss":"{at}/11111111-2222-3333-4444-555555555555/v2.0""#,
            r#""tid":"common","iss":"{at}/common/v2.0""#,
            r#""tid":"{tenantid}","iss":"{at}/{tenantid}/v2.0""#,
            r#""tid":"11111111-2222-3333-4444-555555555555","iss":"https://other.example/11111111-2222-3333-4444-555555555555/v2.0""#,
        ] {
            assert_eq!(person(&entra, &sign_in, claims), Err(WRONG), "{claims}");
        }
    }
}

#[test]
fn a_key_of_one_tenant_does_not_sign_for_another() {
    let entra = provider(ENTRA, "openid profile email");
    entra.set(|b| b.key_members = r#""issuer":"{at}/66666666-7777-8888-9999-000000000000/v2.0","#);
    let sign_in = connect(&entra, App::entra(Tenant::Anyone, CLIENT, SECRET, BACK), MICROSOFT).unwrap();
    assert!(person(&entra, &sign_in, EVE).is_ok());
    assert_eq!(person(&entra, &sign_in, ADA), Err(WRONG));
}

#[test]
fn the_settings_are_those_of_the_providers_pages() {
    let google = App::google("id", "secret", BACK);
    assert_eq!((google.issuer.as_str(), google.scope.as_str()), ("https://accounts.google.com", "openid email profile"));
    assert_eq!((google.client_id.as_str(), google.redirect_uri.as_str()), ("id", BACK));
    assert!(matches!(&google.client_secret, Secret::Text(secret) if secret == "secret"));
    for (tenant, issuer) in [
        (Tenant::One("11111111-2222-3333-4444-555555555555"), "https://login.microsoftonline.com/11111111-2222-3333-4444-555555555555/v2.0"),
        (Tenant::AnyOrganization, "https://login.microsoftonline.com/organizations/v2.0"),
        (Tenant::Anyone, "https://login.microsoftonline.com/common/v2.0"),
    ] {
        assert_eq!(App::entra(tenant, "id", "secret", BACK).issuer, issuer);
    }
}

#[test]
fn many_tenants_need_an_issuer_with_a_place_for_them() {
    let provider = Provider::new();
    let at = &provider.inside.issuer;
    for end in ["", "/", "/v2.0", "/consumers/v2.0", "/uncommon/v2.0", "/common/v2.0/", ONE_TENANT] {
        let app = App { issuer: format!("{at}{end}"), token_issuer: TokenIssuer::PerTenant, ..provider.app() };
        assert!(matches!(SignIn::connect(app, certificates::roots(1), NOW), Err(Error::Settings(_))), "{end}");
    }
}
