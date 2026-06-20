export const validatePairingCode = (value: string) => /^\d{6}$/.test(value);

export const shouldSyncOnVisibility = (visibility: DocumentVisibilityState) => visibility === "visible";
