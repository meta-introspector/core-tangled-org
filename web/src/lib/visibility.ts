type Page = Pick<Document, "hidden" | "addEventListener" | "removeEventListener"> & {
	prerendering?: boolean;
};

export const whenShown = (page: Page = document): Promise<void> => {
	const shown = () => !page.hidden && !page.prerendering;
	if (shown()) return Promise.resolve();
	return new Promise((resolve) => {
		const check = () => {
			if (!shown()) return;
			page.removeEventListener("visibilitychange", check);
			page.removeEventListener("prerenderingchange", check);
			resolve();
		};
		page.addEventListener("visibilitychange", check);
		page.addEventListener("prerenderingchange", check);
	});
};
