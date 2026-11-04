type Values<T extends readonly unknown[]> = { -readonly [K in keyof T]: Awaited<T[K]> };

const pending = (value: unknown): value is PromiseLike<unknown> =>
	typeof (value as PromiseLike<unknown> | null)?.then === "function";

export const joined = <T extends readonly unknown[]>(
	...values: T
): Values<T> | Promise<Values<T>> =>
	values.some(pending)
		? (Promise.all(values) as Promise<Values<T>>)
		: (values as unknown as Values<T>);
