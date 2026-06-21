export function transientStatusDuration(message: string): number | null {
  return message.startsWith("已切换为") ? 1800 : null;
}
