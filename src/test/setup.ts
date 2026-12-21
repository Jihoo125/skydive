import "@testing-library/jest-dom/vitest";
import { vi } from "vitest";

// Mock Tauri IPC APIs cleanly for frontend component tests
vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi.fn(),
}));

vi.mock("@tauri-apps/api/event", () => ({
  listen: vi.fn(async () => () => {}),
}));
