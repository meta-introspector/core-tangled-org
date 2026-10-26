import {
	CompositeHandleResolver,
	DohJsonHandleResolver,
	WellKnownHandleResolver,
	XrpcHandleResolver,
	type HandleResolver
} from "@atcute/identity-resolver";

export const handleResolverUrls = (raw: string | undefined): string[] =>
	(raw ?? "")
		.split(",")
		.map((url) => url.trim().replace(/\/+$/, ""))
		.filter(Boolean);

// no appview cache in the way. a brand new handle resolves right away
const handleResolverFromTheNetwork = (): HandleResolver =>
	new CompositeHandleResolver({
		methods: {
			dns: new DohJsonHandleResolver({ dohUrl: "https://cloudflare-dns.com/dns-query" }),
			http: new WellKnownHandleResolver()
		}
	});

export class FallbackHandleResolver implements HandleResolver {
	readonly #resolvers: HandleResolver[];

	constructor(resolvers: HandleResolver[]) {
		this.#resolvers = resolvers;
	}

	async resolve(...args: Parameters<HandleResolver["resolve"]>) {
		let failure: unknown;
		for (const resolver of this.#resolvers) {
			try {
				return await resolver.resolve(...args);
			} catch (cause) {
				if (args[1]?.signal?.aborted) throw cause;
				failure = cause;
			}
		}
		throw failure;
	}
}

export const handleResolverFor = (urls: string[]): HandleResolver =>
	urls.length === 0
		? handleResolverFromTheNetwork()
		: urls.length === 1
			? new XrpcHandleResolver({ serviceUrl: urls[0] as `${string}:${string}` })
			: new FallbackHandleResolver(
					urls.map(
						(url) =>
							new XrpcHandleResolver({ serviceUrl: url as `${string}:${string}` })
					)
				);
