export interface GuideEntryDto {
  id: string;
  title: string;
  category: string;
  summary: string;
  steps: string[];
  example: string;
  tip: string;
}

export interface GuidePlatformDto {
  known: boolean;
  id: string | null;
  name: string | null;
  matchedBy: string | null;
  appName: string | null;
  appId: string | null;
  windowTitle: string | null;
}

export interface GuideResultDto {
  found: boolean;
  confidence: number | null;
  entry: GuideEntryDto | null;
  platform: GuidePlatformDto | null;
  ocrText: string;
  speech: string;
  sourceNote: string;
  matchedKeyword: string | null;
}
