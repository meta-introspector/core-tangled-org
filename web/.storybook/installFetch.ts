export type FetchResponder = (
	url: URL,
	init?: RequestInit
) => Response | Promise<Response> | undefined;

export const installFetch = (respond: FetchResponder) => {
	const original = window.fetch;
	window.fetch = (async (input: RequestInfo | URL, init?: RequestInit) => {
		const url = new URL(input instanceof Request ? input.url : String(input), location.href);
		return (await respond(url, init)) ?? original(input, init);
	}) as typeof fetch;
	return () => {
		window.fetch = original;
	};
};
