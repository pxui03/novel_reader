export interface AudioEngine {
  onSegment?: (index: number) => void;
  onEnded?: () => void;
  play(): Promise<void>;
  pause(): Promise<void>;
  clear(): Promise<void>;
  pushBase64(data: string): Promise<void>;
  markSegment(index: number): Promise<void>;
  finish(): Promise<void>;
  setSpeed(speed: number): Promise<void>;
}
