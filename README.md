# RWidget

Widget desktop cho Windows 10/11 x64, viết bằng Rust và Win32. Ứng dụng chạy độc lập, không cần cài Rainmeter. Giao diện quản lý bằng tiếng Việt.

**RWidget 0.3** ưu tiên [Flat Blue Theme 1.2f của DD-921](https://visualskins.com/skin/flat-blue). Ứng dụng đọc trực tiếp tệp INI của skin, có hai bố cục dựng sẵn và hỗ trợ một phần cú pháp Rainmeter. Mã nguồn kèm ba skin mẫu do RWidget cung cấp. Hãy lấy gói Flat Blue từ tác giả nếu muốn dùng bộ này.

## Hiệu năng ở bản 0.3

Các skin có `Update` từ 0 đến 16 ms dùng chung đồng hồ hẹn giờ của Windows với mục tiêu 60 lần cập nhật mỗi giây. Widget chậm hơn vẫn dùng bộ hẹn giờ riêng. Ẩn hoặc tạm dừng widget sẽ ngừng cập nhật widget đó. Nhịp thực tế phụ thuộc vào máy và tải hệ thống.

RWidget tính trước các biểu thức Calc ổn định và lưu bố cục của các cột phổ thẳng đứng không chồng nhau. Khi tùy chọn thay đổi, ứng dụng tính lại bố cục. Các trường hợp phức tạp vẫn dùng GDI+. Đồng hồ chỉ có văn bản và ảnh có thể bỏ qua lượt vẽ nếu nội dung hiển thị vẫn giữ nguyên. Hai phụ thuộc trực tiếp vẫn là `windows` và `windows-sys`.

Xem [cách đo và kết quả so sánh với Rainmeter](https://github.com/hoz17/RWidget/tree/main/benchmarks) trên Windows x64.

## Mở Flat Blue

1. Chạy **RWidget.exe**. Với bản portable, giải nén toàn bộ ZIP vào một thư mục có quyền ghi. Nếu bản portable đã có Flat Blue trong thư viện, lần chạy đầu mở bố cục đồng hồ ở giữa.
2. Nếu chưa có skin, tải tệp `flat-blue-theme.rmskin` từ liên kết trên. Kéo tệp lên widget hoặc nhấp phải, chọn **Mở skin .ini hoặc .rmskin…**. RWidget nhận diện bộ này và mở toàn bộ bố cục. Nếu đã cài skin trong thư viện Rainmeter mặc định, dùng menu **Flat Blue** ở khay hệ thống.
3. Nhấp phải vào widget hoặc bấm biểu tượng RWidget ở khay hệ thống. Trong **Flat Blue**, chọn **Đồng hồ ở giữa** (12 widget) hoặc **Thanh ngang và ổ C** (14 widget). Bố cục được tính theo vùng làm việc của màn hình chính. Kéo từng widget để điều chỉnh.
4. Để dùng ảnh đi kèm skin, chọn **Flat Blue → Đặt hình nền Windows…** và xác nhận. RWidget giữ nguyên hình nền cho đến khi bạn đồng ý.

### Thời tiết, âm nhạc và các nút điều khiển

- Thời tiết mặc định là **Hà Nội, °C**. Chọn **Flat Blue → Thời tiết · Open-Meteo** để đổi sang TP. Hồ Chí Minh, Đà Nẵng hoặc New York. Có thể mở riêng `Weather F.ini` để xem °F.
- Dữ liệu [Open-Meteo](https://open-meteo.com/) theo [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/) được làm tròn và ghép với biểu tượng của skin. RWidget dùng tọa độ cố định của thành phố đã chọn, lấy dữ liệu qua HTTPS mỗi 15 phút và thử lại sau 2 phút nếu có lỗi. Khi chưa nhận được dữ liệu, widget hiện `--`.
- Phổ nhạc dùng âm thanh đang phát qua thiết bị đầu ra mặc định của Windows. Ứng dụng tính FFT trong bộ nhớ, không dùng micrô hay lưu âm thanh. Khi máy im tiếng, phổ thu về vạch mảnh. Nếu đổi thiết bị âm thanh trong lúc phát, có thể cần chọn **Tải lại skin**.
- **Cài đặt phổ nhạc…** mở trang General. Bấm vào ô số, nhập giá trị rồi nhấn Enter để lưu hoặc Esc để hủy. Số cột mặc định là 75, cho phép 1 đến 100. Kích thước FFT được làm tròn lên lũy thừa của hai. Trang Colors có 19 màu. Các lựa chọn được lưu trong `flat-blue.conf`, tách khỏi file gốc.
- Chọn **Mở tên bài hát** để xem bài, nghệ sĩ và thời gian. Có thể chọn trình phát ưu tiên trong Media player. RWidget tìm phiên phát của ứng dụng đó, sau đó thử phiên đang hoạt động. Dữ liệu có được phụ thuộc vào trình phát và thông tin mà nó chia sẻ với Windows.
- Trên biểu tượng loa, nhấp trái để tăng âm lượng, nhấp phải để giảm, nhấp giữa để bật hoặc tắt tiếng. Giữ Shift và nhấp phải để mở menu quản lý. Bấm Wi-Fi để mở danh sách kết nối mạng. Các thao tác ngủ, khóa, khởi động lại và tắt máy đều cần xác nhận.
- Máy không có pin có thể hiện `PWR N/A`. WLAN có thể hiện 0% nếu máy dùng Ethernet hoặc Windows không cho phép đọc thông tin Wi-Fi.

## Chạy ứng dụng

1. Khi chưa có phiên đã lưu và chưa nhập Flat Blue, bản tiêu chuẩn mở Pulse ở góc trên bên phải.
2. Kéo widget bằng chuột trái. Nhấp phải vào widget hoặc bấm biểu tượng vòng tròn xanh ở khay hệ thống để mở menu.
3. Chọn **Thư viện skin** để thêm Orbit hoặc Flow. Chọn **Mở skin .ini hoặc .rmskin…** để đọc skin riêng. Bạn cũng có thể kéo tệp lên widget, thả lên file EXE hoặc truyền đường dẫn qua dòng lệnh.
4. Trong **Skin đang mở**, chọn tên widget để đổi kích thước, độ đậm, thứ tự cửa sổ, khóa vị trí, tạm dừng, hiện lại hoặc tắt xuyên chuột. **Đóng skin** chỉ gỡ nó khỏi desktop. **Thoát RWidget** dừng chương trình.
5. Chọn **Sửa file .ini** để mở Notepad. Khi lưu, RWidget kiểm tra thay đổi trong INI và các tệp include khoảng mỗi 1,5 giây. Nếu bản sửa không hợp lệ, ứng dụng giữ widget cũ. Sửa xong chọn **Tải lại skin**. Khi đổi ảnh hoặc phông chữ cũng cần tải lại.

Nếu không thấy biểu tượng, mở vùng biểu tượng ẩn của Windows hoặc chạy EXE lần nữa để bật menu của phiên đang chạy. Nhấn **Thông tin và tương thích** trên từng skin để xem các loại measure, meter và ảnh bị thiếu mà ứng dụng phát hiện. Cảnh báo chưa bao quát mọi tùy chọn.

## Ba skin mẫu

| Skin | Chức năng |
| --- | --- |
| Pulse | Ngày giờ, vòng giây, CPU, RAM, ổ đĩa và mạng. Bấm trực tiếp lên giờ để chuyển 12/24 giờ. Đổi biến `Disk=C:` trong Pulse.ini để chọn ổ đĩa. |
| Orbit | Đồng hồ kim, ngày và vòng đếm giây. |
| Flow | Biểu đồ CPU và RAM tích lũy trong khoảng 30 giây, kèm thời gian hoạt động của máy. |

Tên ngày, tháng và ký hiệu AM/PM lấy theo thiết lập vùng của Windows. Mức CPU và tốc độ mạng cần hai lần lấy mẫu. Giá trị ban đầu có thể là 0.

## Thư viện và bố cục

- Bản EXE độc lập khởi tạo skin mẫu trong `%LOCALAPPDATA%\RWidget\Skins`. Bản portable dùng thư mục chứa EXE nếu có `portable.ini` bên cạnh. Mẫu có sẵn sẽ không bị ghi đè.
- Mục **Skin Rainmeter đã cài** xuất hiện khi thư mục `Documents\Rainmeter\Skins` tồn tại. Với thư mục khác, dùng lệnh mở file. RWidget đọc INI tại chỗ. Để giữ nguyên bản gốc khi chỉnh sửa, hãy sao chép cả bộ skin vào thư viện trước.
- Giữ nguyên cấu trúc thư mục của bộ skin, đặc biệt là `@Resources`. Chép riêng một tệp INI có thể làm mất biến, ảnh và phông chữ.
- Phiên gần nhất ghi trong `session.tsv`. Menu **Bố cục** có ba vị trí lưu. Mỗi bố cục ghi đường dẫn, tọa độ, tỷ lệ, độ đậm, khóa, xuyên chuột và thứ tự cửa sổ. RWidget lưu lại bộ widget đang mở vào `previous.tsv` trước khi chuyển sang bố cục Flat Blue. Dùng **Bố cục → Mở bố cục trước khi đổi Flat Blue** để quay lại. Lưu vào vị trí đã dùng sẽ thay thế bố cục cũ. Ẩn và tạm dừng là trạng thái tạm thời. Skin trong thư mục `Skins` được lưu theo đường dẫn tương đối, nên có thể di chuyển cả thư mục portable. Skin ở nơi khác vẫn dùng đường dẫn tuyệt đối.
- **Khởi động cùng Windows** mặc định tắt. Bật qua menu sẽ đăng ký đường dẫn EXE trong khóa Run của người dùng hiện tại. Hãy tắt mục này trước khi đổi vị trí EXE hoặc gỡ ứng dụng.

## Phạm vi tương thích

| Thành phần | Hỗ trợ hiện có |
| --- | --- |
| Cấu hình | UTF-8, UTF-16 LE/BE có BOM, ANSI theo Windows, tên không phân biệt hoa thường, Variables, `#@#`, @Include, MeterStyle, tọa độ r/R, công thức, tham chiếu measure và %1…%32 |
| Measure | Time, Uptime, CPU tổng và Processor, PhysicalMemory, SwapMemory, Memory, VirtualMemory, FreeDiskSpace, NetIn, NetOut, NetTotal, Power, Process, một số mục SysInfo, String, Calc |
| Âm thanh và thiết bị | Một phần AudioLevel (đầu ra, RMS, Peak, Band), Win7AudioPlugin, NowPlaying qua Windows Media Control và WiFiStatus |
| Hiển thị | String, Bar, Image, Line, Histogram, Roundline, Shape cho hình chữ nhật, elip và đường thẳng. Button, Bitmap và Rotator ở mức cơ bản. Màu RGB(A), hex, nền ảnh, bóng chữ, chú thích và phông TTF/OTF riêng trong @Resources\Fonts |
| Cập nhật | Update, UpdateDivider cho measure, AverageSize, MinValue, MaxValue, InvertMeasure, Percentual, AutoScale, Scale, NumOfDecimals, Substitute dạng văn bản, một số IfCondition, IfAbove/Below/Equal và IfMatch đơn giản |
| Tương tác | Chuột trái, phải, giữa, cuộn và rê chuột. Các lệnh nội bộ như !SetVariable, !SetOption, !MoveMeter, !ShowMeter, !HideMeter, !ToggleMeter, bật/tắt measure và một số lệnh nhóm |
| Chưa hỗ trợ đầy đủ | Lua, plugin DLL, WebParser tổng quát, SVG, biến section nâng cao, regex đầy đủ, toàn bộ lệnh bang, layout gốc của Rainmeter, hiệu ứng Shape và chữ phức tạp, tùy chỉnh từng card mạng và DPI riêng từng màn hình |

RWidget xử lý riêng mẫu tạo cột, trang cài đặt và nguồn thời tiết cũ của Flat Blue bằng Rust. Ứng dụng không chạy Lua, không tải plugin DLL và không truy cập URL tùy ý từ skin. Hiệu ứng lấy màu từ ảnh bìa qua SpotifyPlugin và ColorExtract chưa được hỗ trợ. Cảnh báo về hai plugin này có thể xuất hiện ngay cả khi dùng màu tĩnh mặc định.

Tổng tốc độ mạng lấy từ các giao diện Ethernet, Wi-Fi và PPP đang hoạt động. Số liệu có thể bao gồm mạng LAN và giao diện ảo. SwapMemory dùng giới hạn và mức sử dụng bộ nhớ cam kết của Windows.

### Nhập gói .rmskin

RWidget dùng Windows PowerShell 5.1 và .NET có sẵn để đọc phần ZIP. Chỉ các tệp cấu hình, văn bản, hình ảnh và phông chữ cho phép bên trong Skins được giải nén vào thư mục mới. Với bộ khác Flat Blue, chọn skin cần mở trong danh sách sau khi nhập. RWidget không tải DLL, chạy script của skin hoặc tự thực thi lệnh mở chương trình. Không cài phông vào hệ thống. Chỉ mở gói từ nguồn bạn tin cậy.

Giới hạn gồm 4.096 mục, 32 MiB mỗi tệp và 128 MiB cho gói và dữ liệu đã giải nén. Không hỗ trợ gói mã hóa, một số cấu trúc cũ hoặc môi trường chặn PowerShell. Có thể mở trực tiếp INI cục bộ. Cấu hình và các include tối đa 2 MiB. Ảnh và include phải nằm trong thư mục bộ skin.

### Kiểm chứng

Đã thử hiển thị [Clock](https://github.com/rainmeter/rainmeter/blob/master/Build/Skins/illustro/Clock/Clock.ini), [System](https://github.com/rainmeter/rainmeter/blob/master/Build/Skins/illustro/System/System.ini), [2 Disks](https://github.com/rainmeter/rainmeter/blob/master/Build/Skins/illustro/Disk/2%20Disks.ini) và [Network](https://github.com/rainmeter/rainmeter/blob/master/Build/Skins/illustro/Network/Network.ini) từ illustro. Network hiện N/A cho địa chỉ IP vì dùng WebParser. Các lệnh mở ứng dụng và ổ đĩa trong skin bị bỏ qua. Không phân phối các mẫu illustro trong bộ cài.

Đã thử nhập gói Flat Blue 1.2f, dựng 31 tệp INI, mở hai bố cục, kiểm tra vùng bấm của 9 ô số, 19 ô màu và 10 nút chọn trình phát. Bài thử còn thay đổi số cột, đọc lại tùy chỉnh, khôi phục mặc định và kiểm tra thời tiết qua mạng. Kết quả này không bảo đảm mọi tùy chọn và mọi trình phát đều hoạt động. Bài thử gói mô phỏng kiểm tra việc bỏ qua mã thực thi và từ chối đường dẫn thoát thư mục.

Tham khảo [hướng dẫn Rainmeter](https://docs.rainmeter.net/manual/), [meters](https://docs.rainmeter.net/manual/meters/), [measures](https://docs.rainmeter.net/manual/measures/), [bộ nhớ](https://docs.rainmeter.net/manual/measures/memory/) và [tài nguyên skin](https://docs.rainmeter.net/manual/skins/resources-folder/).

## Dành cho người phát triển

Dùng Rust stable trên Windows x64. Đã thử với `stable-x86_64-pc-windows-gnu`. Hai crate trực tiếp là `windows-sys` 0.59 cho Win32 và GDI+, cùng `windows` 0.58 cho COM và WinRT. Trình đọc INI, bộ tính biểu thức và FFT được viết bằng Rust trong dự án.

```powershell
cargo build --locked --release
cargo test --locked
cargo test --release --locked profile_frames -- --ignored --nocapture
cargo clippy --locked --all-targets -- -D warnings
cargo run --release -- --preview Skins\Pulse\Pulse.ini pulse.png
cargo run --release -- --preview Skins\Flow\Flow.ini flow.png 30
cargo run --release -- "D:\Skins\Clock\Clock.ini"
.\package.ps1
```

`--preview` xuất PNG ở tỷ lệ 100%. Tham số cuối là số giây lấy mẫu tùy chọn, tối đa 120. Script đóng gói tạo `dist\RWidget.exe`, `dist\RWidget-portable-x64.zip` và `dist\SHA256SUMS.txt`.

Để đóng gói bản portable cho cá nhân, truyền đường dẫn đến gói Flat Blue đã tải. Script tạo thêm `dist\RWidget-FlatBlue-x64.zip` từ một thư mục mới, không lấy phiên và dữ liệu cá nhân của bạn.

```powershell
$skin = "$HOME\Downloads\flat-blue-theme.rmskin"
.\package.ps1 -FlatBlueArchive $skin
```

### Chạy thử trên Windows

Cần phiên desktop có khay hệ thống. Kiểm tra Flat Blue cần kết nối tới [API Open-Meteo](https://open-meteo.com/en/docs) và thiết bị đầu ra âm thanh. Các lệnh `--smoke-test` mở widget tạm, lưu bố cục dưới `target` và tự đóng. Dùng một thư mục trống cho lần nhập thử. Tham số `strip` chọn bố cục thanh ngang. Ảnh PNG dùng hình nền trong gói, không thay đổi desktop.

```powershell
cargo run --release -- --smoke-test
cargo test hanoi_live -- --ignored --nocapture
cargo run --release -- --smoke-test $skin
cargo run --release -- --import $skin target\demo
cargo run --release -- --flat-preview target\demo\Skins classic.png
cargo run --release -- --flat-preview target\demo\Skins strip.png strip
```
