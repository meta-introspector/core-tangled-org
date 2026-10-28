import { GATE_CREATE_DELEGATE_NSID } from "#lib/api/delegation.ts";

export const gateUrl = "https://gate.example.test";
export const handleDomain = "orgs.example.test";

export const delegationConfig = {
	delegationUrl: gateUrl,
	delegationDid: "did:web:gate.example.test",
	delegationHandleDomain: handleDomain
};

export type Answer = () => Promise<Response>;

export const created =
	(did: string, controllerDid = "did:plc:alice"): Answer =>
	() =>
		Promise.resolve(Response.json({ did, handle: `acme.${handleDomain}`, controllerDid }));

export const refused =
	(status: number, error: string, message?: string): Answer =>
	() =>
		Promise.resolve(Response.json({ error, message }, { status }));

export const offline: Answer = () => Promise.reject(new TypeError("Failed to fetch"));

export const pdsAnswers =
	(answers: { serviceAuth?: number; getRecord?: number } = {}) =>
	(pathname: string): Response => {
		if (pathname.includes("getServiceAuth")) {
			return answers.serviceAuth
				? Response.json({ error: "AuthRequired" }, { status: answers.serviceAuth })
				: Response.json({ token: "service-auth-jwt" });
		}
		if (pathname.includes("getRecord") && answers.getRecord) {
			return Response.json(
				{ error: "InternalServerError", message: "Repo is not ready yet" },
				{ status: answers.getRecord }
			);
		}
		return new Response(null, { status: 404 });
	};

export const installGateFetch = ({ parameters }: { parameters: Record<string, unknown> }) => {
	const answer = parameters.gate as Answer | undefined;
	const original = window.fetch;
	window.fetch = (input, init) => {
		const url = String(input instanceof Request ? input.url : input);
		if (answer && url.includes(GATE_CREATE_DELEGATE_NSID)) return answer();
		return original(input, init);
	};
	return () => {
		window.fetch = original;
	};
};
