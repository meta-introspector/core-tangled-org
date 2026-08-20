declare global {
	namespace App {
		interface PageData {
			publicConfig?: {
				bobbinUrl: string;
				knotMirrorUrl: string;
				apiUrl: string;
				deliberiUrl: string;
				sitesDomain: string;
				moderationServiceDid: string;
				camoEnabled: boolean;
			};
		}

		interface Platform {
			// worker service bindings, only present when running on Cloudflare
			env?: {
				BOBBIN?: { fetch(request: Request): Promise<Response> };
			};
		}
	}
}

export {};
