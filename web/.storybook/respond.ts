export const hang = () => new Promise<Response>(() => {});

export const serviceAuth = (pathname: string): Response =>
	pathname.includes("getServiceAuth")
		? Response.json({ token: "service-auth-jwt" })
		: new Response(null, { status: 404 });

export const recordWrite =
	(collection: string) =>
	(pathname: string): Response => {
		if (pathname.includes("createRecord")) {
			return Response.json({
				uri: `at://did:plc:alice/${collection}/3lknew`,
				cid: "bafyreibfko5xzzdptcimcaql4tmsaffgr6jhreyjz3tv6nlh34si6k4u7e"
			});
		}
		if (pathname.includes("deleteRecord")) {
			return Response.json({});
		}
		return new Response(null, { status: 404 });
	};
