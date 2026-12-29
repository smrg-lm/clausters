// What an operation takes for a number.

/**
 * `value` as an operand: a number, or a boolean as 0 or 1. Anything else is
 * refused, where the language would make it `NaN` or `0`: an event read by a
 * pattern of numbers, a list inside a list, a value that is missing. The
 * Python client's operators refuse the same.
 */
export function asNumber(value: unknown): number {
    if (typeof value === "number") return value;
    if (typeof value === "boolean") return Number(value);
    const what =
        value === null || value === undefined
            ? String(value)
            : typeof value === "object"
              ? (value.constructor?.name ?? "object")
              : typeof value;
    throw new TypeError(`a number is needed, got ${what}`);
}
