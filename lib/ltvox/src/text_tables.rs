//! 由 `flags.inc` / `cues16.inc` 生成的前端词表与提示表。
#![allow(clippy::all)]

pub const LEXICAL: &str = "|健儿|儿园|儿女|儿媳|儿子|儿孙|儿戏|儿时|儿歌|儿科|儿童|儿语|儿郎|女儿|婴儿|孤儿|宠儿|小儿|幼儿|患儿|新生儿|男儿|育儿|胎儿|";
pub const SUFFIX: &str = "|下|个|串|事|今|件|份|伙|会|伴|儿|劲|卷|双|口袋|叶尖|名|后跟|味|哪|嗓|回|圈|地|块|坡|堆|声|处|大伙|天|头|女孩|字|小孩|工|帮|座|弯|心|手|早|明|昨|本|条|板|枣|样|根|棍|欢|款|歌|正好|段|滚|点|片|玩|玩意|瓜|瓣|瓶|男孩|画|皮|盆|盖|眼|碗|空|窝|粒|绳|缝|老伴|花|行|角|辈|边|这|遍|道|那|里|锅|门|间|阵|面|食|鸟|鼻尖|";
pub const STILL: &str = "|了不起|了却|了如|了得|了断|了无|了然|了结|了解|原样|完全|完善|完备|完好|完工|完整|完美|清凉|清晰|清楚|清清楚楚|清爽|清白|清纯|清醒|清闲|";
pub const ACR: &str = "|ac|ai|api|appletv|ar|asr|cpu|dc|dsp|esp|fpga|fps|gb|gps|gpt|gpu|gtx|hd|hdd|hdmi|html|http|https|id|ios|ip|ir|jpg|lcd|led|mb|mcu|mp|nfc|pc|pcb|pdf|png|pwm|q|rgb|rpi|rtx|sd|sdk|sim|ssd|ssh|stm|tcp|tts|tv|uart|uav|udp|ui|url|usb|ux|vr|";
pub const FUNCS: &str = "|a|all|am|an|and|any|are|as|at|be|but|by|can|could|do|does|don't|for|from|had|has|have|he|her|him|his|i|if|in|is|it|its|just|may|me|my|not|of|on|or|our|she|so|some|than|that|the|their|them|there|this|to|up|us|was|we|were|when|which|will|with|would|you|your|";
pub const LEX: &str = "|a|alexa|an|and|android|away|backup|beautiful|bilingual|bluetooth|breakfast|browser|camera|charger|chatgpt|chotu|codec|codex|cuda|data|desktop|download|drawer|drone|earbuds|email|english|every|favorite|firmware|from|gigabit|gigabits|gigabyte|gigabytes|gigahertz|github|goodbye|great|headphones|headset|hello|hey|hi|hotspot|hurray|ipad|iphone|javascript|kilohertz|laptop|lets|linux|live|lives|login|lovely|macbook|mandarin|marvelous|megabit|megabits|megabytes|megahertz|minute|nvidia|of|offline|ok|okay|online|open|openai|opencl|our|password|playback|podcast|purple|python|raspberry|read|really|restart|router|screenshot|siri|smartphone|soon|speaker|speakers|startup|sure|thank|three|tomorrow|touchscreen|typescript|username|usually|voicemail|voxcpm|webcam|welcome|well|whoa|wi-fi|wifi|windows|with|wow|yay|yes|you|your|youtube|zero|";
pub const CUSTOM: &str = "||";
pub const CLASSMASK: [u32; 45] = [0, 0, 0, 0, 8193, 16480, 65537, 65538, 8258, 32769, 32834, 16416, 32833, 65544, 8196, 65540, 32772, 8257, 67592, 65602, 16450, 65601, 65602, 8194, 8208, 16400, 65538, 16386, 256, 768, 256, 1280, 384, 128, 512, 2048, 640, 512, 512, 1152, 1152, 1024, 1024, 4096, 6144];
pub const RHYMES: [u8; 68] = [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 2, 2, 0, 8, 8, 8, 8, 8, 9, 9, 10, 10, 10, 4, 4, 4, 4, 4, 5, 5, 6, 2, 6, 16, 16, 17, 17, 8, 8, 0, 2, 1, 0, 8];
pub const INITIALS: [u8; 68] = [0, 0, 0, 0, 4, 6, 8, 16, 4, 6, 8, 8, 4, 6, 16, 1, 3, 17, 1, 3, 17, 8, 1, 3, 17, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
pub const ABC: [u8; 208] = [48, 255, 255, 255, 255, 255, 255, 255, 0, 54, 255, 255, 255, 255, 255, 255, 15, 54, 255, 255, 255, 255, 255, 255, 2, 54, 255, 255, 255, 255, 255, 255, 54, 255, 255, 255, 255, 255, 255, 255, 42, 4, 255, 255, 255, 255, 255, 255, 7, 54, 255, 255, 255, 255, 255, 255, 48, 1, 255, 255, 255, 255, 255, 255, 39, 255, 255, 255, 255, 255, 255, 255, 7, 48, 255, 255, 255, 255, 255, 255, 8, 48, 255, 255, 255, 255, 255, 255, 42, 9, 255, 255, 255, 255, 255, 255, 42, 10, 255, 255, 255, 255, 255, 255, 42, 11, 255, 255, 255, 255, 255, 255, 57, 255, 255, 255, 255, 255, 255, 255, 13, 54, 255, 255, 255, 255, 255, 255, 8, 21, 66, 255, 255, 255, 255, 255, 24, 14, 255, 255, 255, 255, 255, 255, 42, 15, 255, 255, 255, 255, 255, 255, 17, 54, 255, 255, 255, 255, 255, 255, 21, 66, 255, 255, 255, 255, 255, 255, 19, 54, 255, 255, 255, 255, 255, 255, 2, 30, 0, 32, 9, 21, 66, 255, 42, 8, 15, 255, 255, 255, 255, 255, 20, 39, 255, 255, 255, 255, 255, 255, 22, 54, 255, 255, 255, 255, 255, 255];
pub const Z_er2: u16 = 9344;
pub const Z_shei2: u16 = 9140;
pub const Z_de5: u16 = 21352;
pub const Z_tan2: u16 = 9225;
pub const Z_pu1: u16 = 5605;
pub const Z_hai2: u16 = 9102;
pub const Z_huan2: u16 = 9870;
pub const Z_de2: u16 = 9064;
pub const Z_wei4: u16 = 18016;
pub const Z_za1: u16 = 4918;
pub const Z_chang2: u16 = 9299;
pub const Z_dei3: u16 = 13224;
pub const Z_le5: u16 = 21355;
pub const Z_wei2: u16 = 9824;
pub const Z_di4: u16 = 17576;
pub const Z_ge5: u16 = 21356;
pub const Z_hang2: u16 = 9294;
pub const Z_yi1: u16 = 5280;
pub const Z_bu4: u16 = 17892;
pub const CUE_COMMON: &str = "|一会儿|一定|一次|一点|一点儿|一直|一起|上午|上面|下一步|下午|下来|下面|不同|不客气|不要|世界|中午|中间|为什么|之前|之后|习惯|事情|今天|从来|他们|以前|以后|仪表盘|任务|传感器|位置|你们|你好|使用|保存|保持|公园|关闭|其他|其实|准备|出去|出来|刚才|到达|前面|加载|发现|只是|可以|可能|右边|后面|听一听|听到|听听|周围|周末|回去|回来|因为|地平线|地方|场景|城市|声音|处理器|大家|大家好|大概|她们|如果|姿态|学校|孩子|安全|完成|对于|小心点|小时候|小朋友|屏幕|工作|左边|已经|希望|常常|平稳|应该|开始|录音|待会儿|怎么|怎么样|想要|或者|所以|手机|打开|按钮|按键|接下来|控制器|播放|教学|数一数|文件|方向|方式|方法|方面|旁边|早上|早上好|时候|时间|明天|昨天|是否|显示|晚上|曾经|有些|有意思|有点|朋友|机会|机场|机头|机翼|标记|检查|模型|模拟器|正在|正常|比赛|比较|没关系|没有|没问题|注意|注意力|活动|清晰|清楚|温度|游戏|点击|然后|现在|生活|电池|电源|电脑|白色|目标|直接|看一看|看看|看见|真是|真的|着陆|知道|确实|确认|稳定|空速表|突然|窗外|第一步|第二步|简单|系统|红色|练习|结束|结果|继续|绿色|老师|自己|航线|花园|蓝色|表示|觉得|计算|设备|设置|设计|试一试|试试|详细|语音|说不定|说起来|调整|谢谢|起来|起飞|跑道|路上|输入|输出|还是|还有|这一次|这个|这样|这里|进行|连接|选择|速度|道路|那个|那么|那边|那里|里面|重要|问题|附近|随后|需要|非常|音量|飞机|飞行|飞行员|驾驶舱|高度|麦克风|黄色|黑色|默认|";
pub const CUE_FUNCTION: &str = "不与且为也了从他会但你到又吗吧呀呢和哦啊啦嘛在地她它就很得我才把是更有每没的着给而能被要让跟过还这那都";
