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
				turnstileSiteKey: string;
				camoEnabled: boolean;
			};
		}

		interface Platform {
			// worker service bindings, only present when running on Cloudflare
			env?: {
				BOBBIN?: { fetch(request: Request): Promise<Response> };
				// verified email → did lookup, populated once by cmd/email-did-migrate
				EMAIL_DID?: { get(key: string): Promise<string | null> };
			};
		}
	}
}

export {};
