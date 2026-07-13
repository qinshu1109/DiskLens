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

MFT 在当前卷解析时触发 `ntfs` crate panic（OS error 87）；应用捕获后成功回退，但旧实现的 panic hook 仍向 stderr 输出。修改后数据在同一路径、同一驱动、同一构建模式下记录。

## 修改后（三次，V2 实际 IPC 路径）

V2 使用 `keep_files_per_dir=0`，扫描后建立后端目录索引，只序列化根摘要和首屏 200 行。`cmd_total_ms` 包含扫描与索引构建；`wall_ms` 包含进程启动与首屏 JSON 输出。

| run | mode | MFT | mft_ms | walk_ms | build_tree_ms | scanner_total_ms | index_ms | cmd_total_ms | serialize_ms | payload_bytes | wall_ms | peak working set |
|---:|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 1 | walkdir | failed | 729 | 827 | 3 | 1560 | 206 | 1767 | 0 | 37,616 | 1883 | 8,785,920 |
| 2 | walkdir | failed | 645 | 883 | 5 | 1534 | 260 | 1795 | 0 | 37,616 | 1884 | 10,555,392 |
| 3 | walkdir | failed | 714 | 913 | 4 | 1631 | 214 | 1847 | 0 | 37,616 | 1932 | 9,584,640 |
| **中位数** | **walkdir** | **failed** | **714** | **883** | **4** | **1560** | **214** | **1795** | **0** | **37,616** | **1884** | **9,584,640** |

三次均扫描 30,000 个文件和 1,201 个目录，累计字节均为 7,680,000，文件叶子保留数均为 0；MFT 失败原因通过结构化字段返回，已捕获 panic 不再污染 stderr。

## 中位数变化

| 指标 | before | after | 变化 |
|---|---:|---:|---:|
| scanner total | 6687 ms | 1560 ms | **-76.7%** |
| compatibility walk | 6088 ms | 883 ms | **-85.5%** |
| tree aggregation | 306 ms | 4 ms | **-98.7%** |
| command to initial result | 6691 ms | 1795 ms | **-73.2%** |
| IPC payload | 7,500,049 bytes | 37,616 bytes | **-99.5%** |
| external wall time | 6817 ms | 1884 ms | **-72.4%** |
| peak working set | 22,130,688 bytes | 9,584,640 bytes | **-56.7%** |

结论：当前环境无法使用 MFT 快速路径时，兼容扫描仍可稳定完成；目录只聚合一次、元数据并行预取、后端索引与首屏分页共同消除了主要 CPU、内存和 IPC 瓶颈。这里的数据只证明该固定夹具和当前机器上的本地性能，不等同于任意真实磁盘或生产环境的绝对耗时。
