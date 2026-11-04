type Values<T extends readonly unknown[]> = { -readonly [K in keyof T]: Awaited<T[K]> };

const pending = (value: unknown): value is PromiseLike<unknown> =>
	typeof (value as PromiseLike<unknown> | null)?.then === "function";

const fulfilled = new WeakMap<PromiseLike<unknown>, { value: unknown }>();

const track = (promise: PromiseLike<unknown>): void => {
	if (fulfilled.has(promise)) return;
	promise.then(
		(value) => void fulfilled.set(promise, { value }),
		() => undefined
	);
};

export const peek = <T>(value: T | PromiseLike<T>): T | undefined => {
	if (!pending(value)) return value;
	return fulfilled.get(value)?.value as T | undefined;
};

export const joined = <T extends readonly unknown[]>(
	...values: T
): Values<T> | Promise<Values<T>> => {
	if (!values.some(pending)) return values as unknown as Values<T>;
	for (const value of values) if (pending(value)) track(value);
	return Promise.all(values) as Promise<Values<T>>;
};
