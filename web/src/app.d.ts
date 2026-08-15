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
			// this is a worker service binding. It is available only when the app runs on Cloudflare.
			env?: {
				BOBBIN?: { fetch(request: Request): Promise<Response> };
			};
		}
	}

	// Vite gives every VITE_* key the any type, through an index signature. This file declares
	// the names of the keys this app reads, so each of them gets a correct type where the code
	// uses it.
	interface ImportMetaEnv {
		readonly VITE_HANDLE_RESOLVER_URL?: string;
		readonly VITE_PLC_DIRECTORY_URL?: string;
		readonly VITE_OAUTH_CLIENT_ID?: string;
		readonly VITE_OAUTH_REDIRECT_URI?: string;
		readonly VITE_OAUTH_SCOPE?: string;
	}
}

export {};
