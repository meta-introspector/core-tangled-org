declare global {
	namespace App {
		interface PageData {
			publicConfig?: {
				bobbinUrl: string;
				knotMirrorUrl: string;
				apiUrl: string;
				knotResolverUrl: string;
				camoEnabled: boolean;
			};
		}
	}
}

export {};
