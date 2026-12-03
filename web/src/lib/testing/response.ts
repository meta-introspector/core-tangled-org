export const jsonResponse = (body: unknown, init: ResponseInit | number = {}): Response =>
	Response.json(body, typeof init === "number" ? { status: init } : init);
