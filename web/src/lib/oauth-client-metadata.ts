const scopes = [
	"atproto",
	"blob:*/*",
	"include:org.tangled.authFull",
	"include:sh.tangled.authFull",
	"rpc:com.atproto.moderation.createReport?aud=*",
	"rpc:com.atproto.repo.createRecord?aud=*",
	"rpc:com.atproto.repo.deleteRecord?aud=*",
	"rpc:com.atproto.repo.putRecord?aud=*",
	"rpc:com.atproto.repo.uploadBlob?aud=*",
	"rpc:com.atproto.server.describeServer?aud=*",
	"rpc:com.bad-example.pocket.getPreferences?aud=*",
	"rpc:com.bad-example.pocket.putPreferences?aud=*",
	"rpc:farm.tranquil.delegation.authorize?aud=*",
	"rpc:farm.tranquil.delegation.createAccount?aud=*",
	"rpc:farm.tranquil.delegation.listControlledAccounts?aud=*"
];

export default {
	client_id: "https://tangled.org/oauth-client-metadata.json",
	client_name: "Tangled",
	client_uri: "https://tangled.org",
	redirect_uris: ["https://tangled.org/oauth/callback"],
	grant_types: ["authorization_code", "refresh_token"],
	response_types: ["code"],
	token_endpoint_auth_method: "none",
	application_type: "web",
	dpop_bound_access_tokens: true,
	scope: scopes.join(" ")
};
