# 内嵌的测试 ROM

`brix.nes` 是本示例唯一内嵌的游戏，编译期经 `include_bytes!` 进固件（只占 flash，不占 RAM）。

| 项 | 值 |
|---|---|
| 标题 | Brick Breaker（打砖块） |
| 作者 | Aleff Correa（2016 NESDev 编程竞赛参赛作品） |
| 大小 / mapper | 24,592 字节，iNES mapper 0（NROM，16 KB PRG + 8 KB CHR） |
| 许可 | MIT |
| 来源 | https://github.com/PunchMSX/BrickBreaker ，仓库里自带的编译产物 `brix.nes`，原样使用 |
| sha256 | `168a4fbb1a69f63f70b831d6b1449a688d180066319164bb68e9f466b545024c` |

选它是因为：**打砖块的操作一眼可辨**——摇杆左右移动挡板、按住 A 瞄准/发球，
推一下摇杆挡板就动，排查「摇杆有没有送到游戏」时不需要猜。

排查历史（换过两个 ROM 都因为「看不出输入生效」被淘汰）：

- **Sliding Blaster**（Zlib）：开场是 "HI BILLY HERE!" 说明画面，跟方向键无关；进游戏后人推不动。
- **Falling**（MIT）：左右能让小人横移，但它是躲云游戏，撞云就结束、画面停住等输入，
  容易和「输入没送到」混淆。

这个 ROM 需要**按几次 START** 才从说明画面进游戏，之后 START 是暂停——所以固件里
开场只自动补一次 START，其余靠按住确定键 0.35 秒手动发。

换 ROM 的话：iNES 格式、mapper 0/1/2/3/4/7/66 之一（`x-nes` 的实现范围；MMC3 是空实现），
把文件覆盖成 `brix.nes` 或改 `src/nes.rs` 顶部的 `include_bytes!` 路径，并在这里补上来源与许可。
PRG 超过 32 KB 的 ROM 要注意 `.bss` 与堆的占用（`Rom` 与 `Nrom` 各拷一份 PRG）。
