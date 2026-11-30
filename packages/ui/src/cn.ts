import { type ClassValue, clsx } from 'clsx';
import { extendTailwindMerge } from 'tailwind-merge';

/** tailwind-merge has to know the custom type-scale tokens, otherwise `text-ui` would be taken for a colour. */
const twMerge = extendTailwindMerge({
  extend: { theme: { text: ['micro', 'ui', 'title'] } },
});

/** Joins class names and lets later Tailwind classes override earlier ones. */
export function cn(...inputs: ClassValue[]): string {
  return twMerge(clsx(inputs));
}
