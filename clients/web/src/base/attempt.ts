// One handler called so that it cannot take the others with it.

/**
 * Calls `handler` and survives it: one that throws loses that message, with the
 * error on the console, and the handlers after it are still called.
 */
export function attempt(handler: () => void): void {
    try {
        handler();
    } catch (error) {
        console.error("a responder threw:", error);
    }
}
