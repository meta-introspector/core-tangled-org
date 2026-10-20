import { XrpcHandleResolver, type HandleResolver } from "@atcute/identity-resolver";

export const handleResolverUrls = (raw: string | undefined, fallback: string): string[] => {
	const urls = (raw ?? "")
		.split(",")
		.map((url) => url.trim().replace(/\/+$/, ""))
		.filter(Boolean);
	return urls.length > 0 ? urls : [fallback];
};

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
	urls.length === 1
		? new XrpcHandleResolver({ serviceUrl: urls[0] as `${string}:${string}` })
		: new FallbackHandleResolver(
				urls.map(
					(url) => new XrpcHandleResolver({ serviceUrl: url as `${string}:${string}` })
				)
			);
