const original = window.fetch;

window.fetch = (async (input: RequestInfo | URL, init?: RequestInit) => {
	const url = new URL(input instanceof Request ? input.url : String(input), location.href);
	if (url.hostname !== "plc.directory") return original(input, init);
	const did = decodeURIComponent(url.pathname.slice(1));
	return Response.json({
		"@context": ["https://www.w3.org/ns/did/v1"],
		id: did,
		service: [
			{
				id: "#atproto_pds",
				type: "AtprotoPersonalDataServer",
				serviceEndpoint: "https://tranquil.example"
			}
		]
	});
}) as typeof fetch;
