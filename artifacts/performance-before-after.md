# Pinkbin V2 扫描性能前后对比

## 基线环境

- 日期：2026-07-14
- 上游 commit：`5d119ae9225d673fe2ce3cde42f10d3a32fb5ef1`
- 系统：Windows，用户 `Administrator`
- Rust：`rustc 1.97.0`
- 构建：`release`
- 路径：`C:\Users\Administrator\Documents\磁盘清理\target\bench-fixture`
- 固定数据：30,000 个 256-byte 文件，1,200 个目录，共 7,680,000 bytes
- 基准驱动：Git 忽略目录 `target/bench-harness`，直接调用现有 `scan_with_stats` 并序列化返回树

## 修改前（三次）

| run | mode | MFT | mft_ms | walk_ms | build_tree_ms | scanner_total_ms | cmd_total_ms | serialize_ms | payload_bytes | wall_ms | peak working set |
|---:|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 1 | walkdir | failed | 307 | 6789 | 295 | 7392 | 7395 | 28 | 7,500,049 | 7533 | 24,981,504 |
| 2 | walkdir | failed | 241 | 6060 | 307 | 6609 | 6612 | 28 | 7,500,049 | 6705 | 20,979,712 |
| 3 | walkdir | failed | 293 | 6088 | 306 | 6687 | 6691 | 22 | 7,500,049 | 6817 | 22,130,688 |
| **中位数** | **walkdir** | **failed** | **293** | **6088** | **306** | **6687** | **6691** | **28** | **7,500,049** | **6817** | **22,130,688** |

MFT 在当前卷解析时触发 `ntfs` crate panic（OS error 87）；应用捕获后成功回退，但 panic hook 仍向 stderr 输出。修改后数据在同一路径、同一驱动、同一构建模式下记录。

