declare global {
	namespace App {
		interface PageData {
			publicConfig?: {
				bobbinUrl: string;
				apiUrl: string;
				knotResolverUrl: string;
				camoEnabled: boolean;
			};
		}
	}
}

export {};
