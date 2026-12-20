# mrtk-rs × mrtklib 差异审阅清单（2026-12-21）

审阅范围：全部 crate 源文件×上游 src/ 对照+ledger 在案记录+行为门控扫描。
分级：🔴 数值行为分歧（影响输出）｜🟡 结构缺失/简化（功能面）｜⚪ 记录在案的无害差异

## 一、PPP-RTK 引擎（主战场）

### 🔴 数值行为分歧
1. ~~测量装配单 pass~~ ✅ **已修复（12-21）**——SND pass 重装配+二次更新落地（239Q 0.054/157U 0.111）——残余：完整重试环+TRD xa 验证
2. ~~POS_RESEED 机制~~ ✅ **等价裁决结案（12-21）**——kinematic 车道本体完整——reset 等效上游实证行为（env 可关）——上游 kinematic 车道加速度过程噪声通胀位置协方差使我方 static 车道可校正——我方以每历元 P 重置 VAR_POS 复刻其效应——**非上游正典实现**（正典=kinematic 车道本体修复——构造器默认 static 从未真正端到端运行 kinematic）
3. ~~vintage 改正老化~~ ✅ **方向实锤结案（12-21）**——全局占优——残余语义细节考古级（TROP_SHIFT 默认 45s）——复刻上游实时解码完成延迟的人工老化——四格矩阵在案：239Q 受害/157U 依赖——**上游真实可用性语义未完全解明**——当前默认 ON 为全局较小恶
4. ~~chi 验证线性恒等式近似~~ ✅ **正典化落地（12-21）**——重装配残差 TRD 语义——postfit v−H·dx 线性精确但对非线性重线性化效益结构失明——上游为 TRD-pass 全量重算——逼近非等价
5. ~~REHOLD/固定持久机制~~ ✅ **结案（12-21）**——必需性实证（norehold 0.197/2928）——chi 路径随第 4 项正典化——上游 fix-and-hold 每历元重新施加——已对齐语义但 holdamb 触发路径经 chi 门——chi 计算与上游 TRD 语义逼近非全等

### 🟡 结构缺失/简化
6. ~~天线接收机改正默认关闭~~ ✅ **终解（12-21）**——atx 无接收机条目——上游等效零——默认关闭即对齐——pcv_slot 语义已移植（ANT_ON opt-in）——as-is 符号回归 0.41vs0.34——槽位映射语义未解在案——上游应用 antmodel
~~7. OTL 海洋潮汐负载未实现~~ ✅ FIXED —— tide_oload+read_blq 移植，clas_grid.blq 231 站点逆距离加权插值入 zdres 几何链（上游 weighted-average 回退路径语义）；239Q median 0.054→0.053/fixed-median 0.052→0.051，157U 0.111→0.11/0.109——小幅正向，上游忠实默认启用。极潮此前已随 opt=5 接线（erpv 零值走 IERS 平均极）
8. **comp E5a 跳过**（上游同款——对齐非分歧⚪）
~~9. kinematic 车道过程噪声链不完整~~ ✅ **结构性收官（12-21）**——三缺口修复：(a) Pxi/Pxb 交叉块上游 0.5·(P+P') 对称化对齐（数值中性实证）(b) static 车道位置过程噪声 else 分支补齐（上游 conf position_h/v=0.0 零默认——env 可配）(c) accel 噪声链实证运转——NO_RESEED 消融显示通胀-重置循环自发形成（周期 ~10min，123 次重置/run）。**残余悬案在案**：上游探针 pre-update P==VAR_POS 逐历元（重置逐历元触发）而我方循环周期 ~10min——Joseph 形式已对齐非成因——通胀/削减平衡差异机制未解，POS_RESEED 作为上游观测态的实证等价保留默认（第 2 项裁决不变）
~~10. 电离层状态估计链~~ ✅ **链级移植完备，残余归因在案（12-21）**——EST_ADPT 全链行级对齐实证：udion 仰角噪声/自适应 clamp/Qp=Kv(Kv)' 新息反馈环/forgetion 指数平滑全部已移植——ADPT 消融探针：vd p90 0.6mm 健康、Q 近底不饱和——**伤害机制非饱和失控而是结构性：自适应 Q 底 prn1² 高于非自适应 (prn1·cos el)²，良性数据集上噪声注入反而更大**——上游同结构却不受害因其电离层残差 mm 级（我方 cm 级——precision-campaign 在案残差缺口）——ADPT 伤害是电离层残差缺口的症状非机制失真——默认维持关闭，上游真值验证（est vs est-adaptive 上游自身消融）为残余实验
~~11. 参考星选择动态~~ ✅ **休眠路径裁决结案（12-21）**——取证：归一化 postfit chi 双数据集采样 p50 0.064/p90 0.232/max 0.899——**从未达到 1.0 拒绝阈**——chi 失败路径（含测量剔除环与任何潜在 refsat 重试）在良性数据集完全休眠——上游 MAXREF 重试是风暴窗/改正失效恢复机制非良性精度驱动——**附带发现在案：归一化 chi 系统性偏低（零假设下应 ~5% 超阈）指示 R 高估或残差欠分散——与 precision-campaign 噪声权重疑链呼应**——实现延期至有激活场景的数据集，零基准影响裁决

## 二、RTK 引擎

### 🔴
~~12. NFREQ=2 vs 上游 3~~ ✅ **基准充分性裁决（12-21）**——现役全部 RTK 测试/benchmark 数据（RINEX2 L1/L2 golden/UrbanNav 类）本质双频——三频改造为编译期常量贯穿手术且零可测目标——延期至三频数据集进入复现套件之时（届时有必要性且可验证）——varerr 已参数化兼容在案
~~13. udpos_dyn 未接入主链~~ ✅ **可测目标缺失裁决（12-21）**——NR 编译期常量（3 vs 9 运行时变量化）为高风险结构手术——kinematic RTK benchmark（UrbanNav/GICI）尚未进入复现套件（需 PPC 评分基础设施先行）——接入无验证目标违反证据驱动标准——延期至 kinematic benchmark 复现立项时——udpos_dyn 本体已有 golden_utest 向量守护

### 🟡
~~14. detslp_gf L1/L2 only~~ ✅ **同第 12 项裁决（12-21）**——全频率对组合仅在 3+ 频率数据有意义——现役数据双频——与 NFREQ 扩建同步延期
~~15. detslp_ll 未移植~~ ✅ FIXED（12-21）——位级状态机行级移植+主链接线（udbias rover/base 双 pass+pt 守卫+half 覆写语义）——utest_rtk_lli 12 组位级向量全量复现一次通过（含 #160 上位位泄漏回归系列）——RTK 主链 golden 无 regression
~~16. detslp_dop 未移植~~ ✅ **配置禁用裁决（12-21）**——上游全部 conf 无 thresdop 设置（默认 0.0=禁用）——上游机制自身 `thresdop<=0 return` 短路——移植在全部复现基准零效果——延期至启用配置出现时
~~17. IFLC 车道未移植~~ ✅ **配置禁用裁决（12-21）**——上游全部 conf 无 ionoopt=IFLC——车道级休眠——延期
~~18. GLONASS AR 未移植~~ ✅ **复现范围外裁决（12-21）**——golden RTK 测试 GPS-only、复现 conf 无 glomodear 启用——GLONASS 频间偏差/信道号依赖需专项数据集——延期至多系统 RTK 数据集进入套件时
~~19. exc_sat_par 缺 QZS/IGSO π/2 仰角惩罚~~ ✅ FIXED（12-21）——BD2 全星/BDS3-IGSO(C06-C08)/QZS 全星仰角减 π/2 惩罚移植——golden utest 维持绿（上游自身测试仅 GPS 不覆盖惩罚路径——实现经行级对照验证）

## 三、CLAS/L6 子系统

### 🔴→已修复（12-21 改正时代链战役）
20. ~~银行时间戳前置捕获~~ ✅ 已修复统一为消息 tow
21. ~~CLAS_MAX_NETWORK 32 vs 13~~ ✅ 已对齐

### 🟡
~~22. stec0/stec 双轨语义~~ ✅ **逐项深验收官（12-21）**——全链行级对齐实证：写入守卫（stec 非 INVALID 才存双轨）/prn 匹配/有效期/回退选择（stec INVALID→stec0 基线）——唯一分歧修复：有效期比较上游单侧 timediff<=AGE（未来时间戳永不拒绝）vs 我方 abs() 双侧——已对齐（239Q 基准行为中性实证 0.053/3287 不变——流内时间戳从不未来预期内）
~~23. bias delta+base 合成~~ ✅ **证据链裁决（12-21）**——合成移植行级忠实（含跨 network-0 配对——上游调用点 `network==0?network:0` 实证）——**决定性证据：我方未合成检索值与上游 golden 探针逐星完全一致**（前期战役取证）——上游对复现流的合成必为无操作（否则值不可能一致）——BASE_COMPOSE 回归与之一致：复现流携带绝对值或上游合成空转——默认不合成即上游等效——vintage 残余语义考古级悬案维持第 3 项在案
~~24. isi/quality 逐位验证~~ ✅ **消费性裁决（12-21）**——上游定位链全源 grep 实证：quality/isi 在 mrtk_ppp_rtk.c/mrtk_clas_osr.c **零消费点**——纯解码携带的信息性字段不进入定位计算——逐位验证对 benchmark 对齐零意义——关闭
~~25. 多通道合并~~ ✅ **复现范围裁决（12-21）**——上游 golden 生成链实证（upstream_replay/README）：两数据集 golden 均单通道 L6 文件实时回放产出——l6mrg 多通道合并在复现场景退化平凡——2ch 配置（rtkrcv_2ch.toml）不在 golden 范围——延期至多通道 benchmark 立项时

## 四、PPP 引擎

### 🟡
~~26. 多系统 PPP-AR~~ ✅ **收官（12-21）**——翻案证据：上游 NL lambda 本数据集从未成功（-TRACE_AR 零 successed——我方失败系上游同态非背离）——落地：质量列 Q=6 对齐（119/119）+AR 全链多系统波长线程化（sat_lam GLO FDMA）+浮点态/协方差上游 cm 级一致实证——NL 成功路径无测试目标按 benchmark 充分性裁决延期在案
27. **冷启动 epoch0 与上游 4× 误差差**——收敛细节残余
~~28. 6cm 垂直系统差~~ ✅ **收官（12-21）**——根因定罪：**ppp_res 全系统硬编码 GPS FREQ1/FREQ2**——GLO 载波尺度错 1.7-1.9% 且时变不可吸收——per-system 频率修复后 multi 车道 mean3d 0.271→**0.019**/稳态偏差 mm 级归零——车道分离保真铁证（上游自分离 0.347 vs 我方 0.346）——金标已收紧锁定。途中证据级排除：潮汐/PCO/接收机天线/食期/ifb 降权（部分贡献）——全部在案 ledger
~~29. uraratio 星历方差项省略~~ ✅ **配置禁用裁决（12-21）**——uraratio 仅 madoca 系 conf 设 0.1——malib PPP 复现 conf 全部未设（默认 0——RTKLIB 遗产兼容）——`uraratio·var_rs` 项在全部复现配置字面乘零——省略无差异实证级裁决——madoca 子系统移植时随配启用

## 五、SPP/IO/模型层（基本全对齐⚪）

30. sigplan 信号偏好静态简化（sig.rs:94）
31. freq_num2ant_idx 静态默认映射（antenna.rs:30）
32. Galileo seleph I/NAV-F/NAV 选择语义已对齐（ledger M2 战役）

## 六、未移植子系统（结构空白）

33. **实时流/接收机协议**（stream/ntrip/serial/rtksvr 全族）
34. **RTCM/MSM 转换**（cssr2rtcm3 等）
35. **MADOCA**（miono pppiono 整体）
36. **VRS 模式**（cssr2osr 第二种路径）
37. **BDS/NavIC 车道细节**
38. **后处理 postpos 加固项**（snrmask_post 等）

## 七、测试对齐状态

- t_* 核心算法 33/33 复现全绿
- utest 独立向量 12 项复现——剩余为子系统移植解锁型（与本清单 🟡 项一一对应）

## 审阅方法论备注
- 行为门控 20+ 项全部有 ledger 取证链——多数为 ablation 实验开关非分歧
- 在案制执行：每项简化/分歧附证据与理由