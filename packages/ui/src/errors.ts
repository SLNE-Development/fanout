/**
 * How shared components (toasts, error states, confirm dialogs) turn a thrown value into German text. Each app
 * registers its own formatter once at startup (`setErrorFormatter(errorMessage)`), e.g. to unwrap API errors.
 */

type Formatter = (error: unknown) => string;

function defaultFormatter(error: unknown): string {
  if (typeof error === 'string') return error;
  if (error instanceof Error && error.message) return error.message;
  return 'Unbekannter Fehler.';
}

let formatter: Formatter = defaultFormatter;

export function setErrorFormatter(fn: Formatter): void {
  formatter = fn;
}

/** German, user-facing message for any thrown value. */
export function formatError(error: unknown): string {
  if (typeof error === 'string') return error;
  return formatter(error);
}
