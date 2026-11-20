export type DoctorCheck = {
  name: string;
  ok: boolean;
  detail: string;
  remedy: string;
};

export type DoctorReport = {
  ok: boolean;
  socket: string;
  checks: DoctorCheck[];
};
