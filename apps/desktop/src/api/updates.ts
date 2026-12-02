export type RuntimeUpdate = {
  installed: string;
  available: string;
  default: boolean;
  instances: number;
  commands: string[];
};

export type ImageUpdate = {
  installed: string;
  available: string;
  android: string;
  variant: string;
  used_by: string[];
  commands: string[];
};

/// The JSON printed by `bdroid update check --json`.
export type UpdateCheck = {
  up_to_date: boolean;
  runtimes: RuntimeUpdate[];
  images: ImageUpdate[];
  errors: string[];
};
