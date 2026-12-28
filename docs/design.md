# mrtk-rs — MRTKLIB Rust 重写设计文档

日期：2026-12-18
状态：历史设计文档（2026-12-25 标注）——早期 v1 范围和里程碑已被后续实施超越；保留本文作为架构动机和设计约束参考，不再作为当前任务清单或覆盖率依据。当前状态以 `COVERAGE.md`、`TASKS.md` 和 `ledger.md` 为准。

## 意图与动机

为 Rust GNSS 生态提供一个现代化开源定位库。MRTKLIB（h-shiono）是当前 RTKLIB 谱系中最完整的开源实现（SPP/RTK/PPP/PPP-RTK/VRS、CLAS/MADOCA/HAS/B2b，BSD 2-Clause），但其 C11 代码继承了 RTKLIB 的架构负担：进程级 static 状态（`prtk_ctx`、`decoderaw`）、大结构体手工内存管理、多实例隔离破裂。Rust 重写可以以所有权模型天然消解这些缺陷，同时为生态提供类型安全的现代库。

**不是**另一个不成熟的重写：核心数值算法保真移植并以 MRTKLIB 输出做数值等价验证，继承其经过 98/196 站日量化验证的精度遗产。

## 目标 / 非目标 / 反目标

### 目标
- v1：后处理核心完整链路——RINEX 3.x 读写、精密星历（SP3/CLK）、Bias-SINEX、SPP、RTK、PPP（含 PPP-AR 模糊度固定）
- 数值保真：核心算法输出与 MRTKLIB 参考输出在容差内一致（bitwise 不现实，目标 <1µm/1e-5 周）
- idiomatic Rust 外围 API：`no_std`-possible 核心 + 标准库外围分离；无 unsafe（除 LAPACK 绑定可选）；编译期类型区分状态机
- crate 分层发布到 crates.io，文档齐全（docs.rs）

### 初始 v1 非目标（历史范围，已不再代表现状）
- CLAS/MADOCA L6、PPP-RTK/VRS 引擎（当时计划 v2；现已部分实现）
- 实时流服务/NTRIP（当时计划 v3；现已部分实现）
- Galileo HAS / BeiDou B2b（当时计划 v2+；现已部分实现）
- 接收机原始格式解码器全部（当前仍为按需/corpus-driven partial port）
- GUI、可视化（仍非目标）

### 反目标（即使技术可行也算失败）
- 精度回归：同输入下输出偏离 MRTKLIB 参考超过容差
- 重写上游已有的成熟 Rust crate（rinex 解析若生态已有合格实现则复用而非重写——需评估 gnss-rs/rinex 质量后定）
- unsafe 蔓延 / 绕过所有权模型的全局状态复刻（把 `prtk_ctx` 翻译成 `static mut` 是最差结果）

## 约束

- 上游 license BSD 2-Clause：完整上游 copyright notice、条件和免责声明集中保存在根目录 `LICENSE-MRTKLIB`，归属关系在 `NOTICE` 说明；逐行移植文件继续用 `fidelity:` provenance 注释指向上游来源。新写 Rust 实现 MIT OR Apache-2.0 双许可，移植部分不脱离上游 BSD 条款
- MRTKLIB 兼容性验证锚固定：`develop @ b9bf8206`（448-test matrix）。`b9bf8206` 之后的 upstream develop 变动单列为 roll-forward 工作，不回溯改写该锚
- 验证数据：MRTKLIB 测试套件的数据集（`~/.cache/mrtklib-data`，EuRoC 式本地复现）+ IGS 站日数据抽样
- Rust edition 2021/2024，MSRV 待定（建议 1.85+）
- 不复制上游缺陷：审计发现的算法缺陷（CLAS 引擎 GF 无速率补偿等）不移植到 v1 范围，但 RTK 引擎的兄弟副本分叉需逐案决策

## 方案（已选定）

考虑的三种策略：A 全保真移植 / B 全新重写 / **C 分层混合（选定）**——核心数值算法保真移植 + 外围 idiomatic 重写。理由：保真核心锁定精度验证锚，外围重写吃到所有权模型红利（MRTKLIB 最大架构缺陷正是 static 状态）。

v1 范围选定：后处理核心（SPP/RTK/PPP-AR）。CLAS/实时流后置。

## Crate 分层结构

```
mrtk-rs/                      (workspace)
├── 
│   ├── mrtk-core/               # 时间系统、坐标变换、矩阵运算、常数 — no_std 目标
│   ├── mrtk-nav/                # 星历/导航数据结构与内存模型（ephemeris, precise eph, biases）
│   ├── mrtk-io/                 # RINEX/SP3/CLK/Bias-SINEX 读写（或复用 rinex crate 的适配层）
│   ├── mrtk-models/             # 大气（GMF/NMF/电离层）、潮汐、天线 PCV、相对论、相位缠绕
│   ├── mrtk-filter/             # Kalman 滤波核心、LAMBDA 整数最小二乘（保真移植区）
│   ├── mrtk-spp/                # SPP 引擎
│   ├── mrtk-rtk/                # RTK 引擎（相对定位、SD/DD、模糊度固定）
│   ├── mrtk-ppp/                # PPP + PPP-AR 引擎
│   └── mrtk-cli/                # `mrtk-rs` 命令行（仿 mrtk post 接口）
└── tests/
    └── reference-validation/    # 与 MRTKLIB 输出的数值等价测试
```

关键设计决策：
- **状态实例化**：所有引擎状态为显式 `struct`，`Solver::new()` 返回实例，无 lazy_static/static mut——这是重写的第一红利，直接消解 prtk_ctx 类缺陷
- **观测/星历所有权**：`Nav`/`Obs` 用 arena 或索引引用替代 C 的指针共享；大数组（MAXSAT×NFREQ）用 const generics 或 Box 堆分配
- **保真边界**：LAMBDA、filter 更新（Joseph form）、大气映射函数、GF/MW 周跳检测数学——逐行对照移植，注释引用 MRTKLIB 源文件行号
- **外围自由**：RINEX 解析用 parser combinator 或手写的 idiomatic 实现；配置用 serde+TOML；错误处理 thiserror

## 验证策略（保真的核心保障）

1. **黄金参考生成**：用 MRTKLIB C 版跑标准测试数据（IGS 站 RINEX + 精密产品），记录每 epoch 的状态向量/残差/模糊度/解——作为 fixture
2. **分层验证**：
   - 单元级：每个保真函数对 fixture 中间值（如 LAMBDA 输入输出对）
   - 引擎级：同输入全程跑，epoch-by-epoch 比较解向量（位置 <1µm，模糊度浮点值 <1e-4 周）
   - 端到端：精度指标对齐（PPP-AR 固定率、3D RMS 与 C 版统计一致）
3. **CI 守门**：任何数值偏差超容差即 fail；容差收紧而非放松
4. 差分模糊测试：随机 RINEX 切片同时喂两实现比较（后期）

## 里程碑（粗粒度）

| 阶段 | 内容 | 出口标准 |
| --- | --- | --- |
| M0 骨架 | workspace、CI、core 时间/坐标/矩阵 | rinex 时间读写 roundtrip |
| M1 数据层 | nav/io/models + RINEX 读取 | 读入 IGS 数据并复现 C 版星历插值中间值 |
| M2 SPP | 单点定位全链 | IGS 站 24h SPP 与 C 版逐 epoch 一致 |
| M3 RTK | 相对定位 + LAMBDA + AR | 基线解固定率/RMS 与 C 版一致 |
| M4 PPP | PPP float + AR | 98 站日子集 median 3D RMS 对齐 C 版（cm 级） |
| M5 发布打磨 | API 文档、crate 发布、示例 | crates.io 发布 + 完整文档 |

工作量提示：MRTKLIB 对应代码约 4 万行 C（含注释/表），保真移植+验证预计每人月级投入以月计，非周计。

## 遗留问题（builder 自定）

- MSRV 具体值、no_std 做到什么程度（核心 crate 争取）
- rinex crate 复用 vs 自写：评估后决定（gnss-utils/rinex 近年质量提升明显）
- LAPACK：纯 Rust 线性代数（nalgebra/faer）vs LAPACK 绑定——建议 faer/nalgebra，LAMBDA 矩阵规模小无需外部 LAPACK
- 并行：rayon 用于多站批处理（后期）
