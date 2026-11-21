export const registerRefreshWorker = async (): Promise<void> => {
	try {
		await navigator.serviceWorker?.register("/service-worker.js", {
			type: "module",
			updateViaCache: "none"
		});
	} catch {
		// private browsing can deny even the serviceWorker getter
	}
};
