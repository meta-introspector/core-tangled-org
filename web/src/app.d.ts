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
	}
}

export {};
