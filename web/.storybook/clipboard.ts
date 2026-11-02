export const stubClipboard = (writeText: (text: string) => Promise<void>) => {
	Object.defineProperty(navigator, "clipboard", {
		value: { writeText },
		configurable: true
	});
};
