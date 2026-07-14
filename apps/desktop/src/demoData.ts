import type { AdvisorResponse, DirectorySummary, ScanResult } from './types';

const gib = 1024 ** 3;

function directory(
  name: string,
  path: string,
  sizeGiB: number,
  fileCount: number,
  options: Partial<DirectorySummary> = {},
): DirectorySummary {
  return {
    kind: 'directory',
    name,
    path,
    size: Math.round(sizeGiB * gib),
    file_count: fileCount,
    child_count: 8,
    top_extensions: [
      { ext: 'dat', bytes: Math.round(sizeGiB * gib * 0.42), count: Math.round(fileCount * 0.36) },
      { ext: 'log', bytes: Math.round(sizeGiB * gib * 0.23), count: Math.round(fileCount * 0.31) },
      { ext: 'cache', bytes: Math.round(sizeGiB * gib * 0.18), count: Math.round(fileCount * 0.2) },
    ],
    scaffold_id: null,
    modified_time: 1_751_846_400,
    related_application: null,
    protected: false,
    protection_reason: null,
    extension: null,
    risk_assessment: {
      level: 'unknown',
      source: 'unknown',
      reason: '演示数据',
      confidence: 'low',
      analyzed_at: null,
      evidence_hash: null,
      stale: false,
    },
    cleanup_scope: 'specific_items',
    evidence_hash: null,
    error: null,
    ...options,
  };
}

export const DEMO_DIRECTORIES: DirectorySummary[] = [
  directory('Windows', 'C:\\Windows', 42.6, 186_402, {
    protected: true,
    protection_reason: 'Windows 系统目录',
    related_application: 'Windows',
  }),
  directory('Users', 'C:\\Users', 38.2, 94_821, {
    protected: true,
    protection_reason: '用户数据根目录',
    related_application: 'Windows 用户资料',
  }),
  directory('WeChat Files', 'C:\\Users\\alex\\Documents\\WeChat Files', 24.8, 35_091, {
    scaffold_id: 'wechat',
    related_application: '微信',
  }),
  directory('SteamLibrary', 'C:\\Program Files (x86)\\Steam\\steamapps\\common', 18.7, 16_220, {
    protected: true,
    protection_reason: '应用安装目录',
    related_application: 'Steam',
  }),
  directory('Android', 'C:\\Users\\alex\\AppData\\Local\\Android', 13.3, 48_120, {
    related_application: 'Android Studio',
  }),
  directory('Downloads', 'C:\\Users\\alex\\Downloads', 10.9, 2_492, {
    related_application: '文件资源管理器',
  }),
  directory('NVIDIA', 'C:\\ProgramData\\NVIDIA Corporation\\Downloader', 7.4, 3_418, {
    protected: true,
    protection_reason: 'ProgramData 系统应用数据',
    related_application: 'NVIDIA',
  }),
  directory('npm-cache', 'C:\\Users\\alex\\AppData\\Local\\npm-cache', 6.8, 61_282, {
    related_application: 'Node.js',
  }),
  directory('Temp', 'C:\\Users\\alex\\AppData\\Local\\Temp', 5.4, 12_431, {
    related_application: 'Windows 临时文件',
  }),
  directory('Pictures', 'C:\\Users\\alex\\Pictures', 4.9, 4_011, {
    related_application: '照片',
  }),
  directory('Projects', 'C:\\Users\\alex\\Projects', 3.7, 28_551, {
    related_application: '开发工具',
  }),
  directory('OneDrive', 'C:\\Users\\alex\\OneDrive', 2.2, 8_208, {
    related_application: 'Microsoft OneDrive',
  }),
];

export const DEMO_SCAN_RESULT: ScanResult = {
  root: directory('Windows (C:)', 'C:\\', 188.4, 521_336, {
    child_count: DEMO_DIRECTORIES.length,
    protected: true,
    protection_reason: '磁盘根目录',
  }),
  page: {
    items: DEMO_DIRECTORIES,
    total: DEMO_DIRECTORIES.length,
    offset: 0,
    limit: 200,
  },
};

export const DEMO_ADVICE: AdvisorResponse = {
  summary: '这是微信桌面端保存聊天图片、视频、文件和缓存的目录。',
  category: '通讯应用数据',
  risk_level: 'medium',
  confidence: 'medium',
  can_delete_whole_directory: false,
  safe_items: [],
  keep_items: ['聊天记录', '原始图片与文件'],
  possible_effects: ['清理错误可能导致历史附件不可用'],
  recommended_actions: ['只选择已确认的具体缓存项'],
  estimated_reclaimable_bytes: null,
  requires_manual_review: true,
  evidence_notes: ['根据目录名与扩展名分布'],
  warnings: [],
  suggested_scaffold: 'wechat',
  response_language: 'zh-CN',
  structured_output: true,
  response_mode: 'structured_json',
};

export const DEMO_VOLUME = {
  total: 256 * gib,
  used: 188.4 * gib,
  free: 67.6 * gib,
  reclaimable: 31.6 * gib,
};
