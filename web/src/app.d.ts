declare global {
	namespace App {
		interface PageData {
			publicConfig?: {
				bobbinUrl: string;
				knotMirrorUrl: string;
				apiUrl: string;
				sitesDomain: string;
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

	// vite types every VITE_* key as any through an index signature; naming the ones we
	// read gives them a real type at the point of use
	interface ImportMetaEnv {
		readonly VITE_HANDLE_RESOLVER_URL?: string;
		readonly VITE_PLC_DIRECTORY_URL?: string;
		readonly VITE_OAUTH_CLIENT_ID?: string;
		readonly VITE_OAUTH_REDIRECT_URI?: string;
		readonly VITE_OAUTH_SCOPE?: string;
	}
}

export {};
