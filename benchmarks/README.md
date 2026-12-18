# Benchmark Flat Blue trên Windows x64

Bộ đo so sánh RWidget với [Rainmeter 5.0.0.5385](https://github.com/rainmeter/rainmeter/releases/tag/v5.0.0.5385). Cả hai chạy ở chế độ portable trong hai thư mục mới. Script chỉ cần Python 3.9 trở lên với thư viện chuẩn. RWidget hoạt động độc lập với Python.

## Kết quả

Trung vị của ba lượt trên mỗi cấu hình, tổng cộng 24 lượt trên Windows 10 x64, Intel Core i5-12400F, 12 luồng, 96 DPI. Số trong ngoặc là khoảng thấp nhất đến cao nhất. Các số liệu phản ánh hai ứng dụng trên máy thử. Chúng không tách riêng ảnh hưởng của ngôn ngữ lập trình.

| Tải | Ứng dụng | RAM thường trú (MiB) | Triệu chu kỳ CPU/giây | Cập nhật/giây | Mở đủ widget (ms) |
| --- | --- | ---: | ---: | ---: | ---: |
| 6 widget | RWidget 0.3 | 18,69 | 3,48 (2,89–5,86) | — | 115,4 |
| 6 widget | Rainmeter 5.0 | 24,89 | 7,52 (3,51–10,40) | — | 206,9 |
| 75 cột, 33 ms | RWidget 0.3 | 20,34 | 21,83 (17,66–28,30) | 21,36 | 129,9 |
| 75 cột, 33 ms | Rainmeter 5.0 | 26,97 | 71,20 (54,35–75,72) | 21,32 | 214,6 |
| 75 cột, 10 ms | RWidget 0.3 | 20,34 | 45,87 (43,64–58,33) | 60,00 | 107,7 |
| 75 cột, 10 ms | Rainmeter 5.0 | 26,91 | 139,71 (115,20–158,99) | 63,72 | 194,6 |
| Âm thanh đầu ra | RWidget 0.3 | 22,84 | 69,96 (58,12–95,60) | — | 126,3 |
| Âm thanh đầu ra | Rainmeter 5.0 | 28,84 | 82,21 (47,14–151,91) | — | 227,0 |

Ở `Update=10`, nhịp cập nhật của RWidget tăng từ 40,04 lên 60,00 (59,92–60,08) lần/giây. Trung vị số chu kỳ CPU mỗi giây giảm 81,2% so với [bản 0.2](https://github.com/hoz17/RWidget/commit/185268c941ded65a29bbf5bb96cc36bb35e1d039). Hai đợt đo thực hiện riêng trên cùng máy. Khi so sánh chi phí ở cùng nhịp, nên xem thêm hàng 33 ms. Chi phí chạy nền và xung nhịp máy có thể thay đổi giữa các lượt.

## Chạy lại

Dùng Windows x64 với phiên desktop có khay hệ thống và tỷ lệ màn hình 100% (96 DPI). Để chạy bài âm thanh cần thiết bị đầu ra mặc định. Đóng các phiên Rainmeter và RWidget đang chạy trước khi thử. Các widget thử nghiệm tự mở và đóng sau mỗi lượt. Chỉ dùng tệp thực thi, phông chữ và skin từ nguồn bạn tin cậy.

1. Chuẩn bị bản [Rainmeter portable](https://docs.rainmeter.net/manual/installing-rainmeter/) trong `target\bench\rm` hoặc truyền tham số `--rainmeter` trỏ tới thư mục chứa Rainmeter.exe, Rainmeter.dll, Rainmeter.exe.config, Languages và Defaults.
2. Tải gói [Flat Blue 1.2f của DD-921](https://visualskins.com/skin/flat-blue). Có thể dùng thư mục đã nhập chứa `@Resources` qua tham số `--skin`. Khi tạo bản nhập mới, dùng thư mục trống.
3. Từ thư mục gốc của dự án, chạy các lệnh sau trong PowerShell. Tùy chọn `--rwidget` nhận đường dẫn EXE nếu cần đo bản khác.

```powershell
cargo build --release --locked
cargo run --release --locked -- --import "$HOME\Downloads\flat-blue-theme.rmskin" target\demo
python benchmarks/compare.py --skin "target\demo\Skins\flat-blue-theme\Flat Blue Theme" --rounds 3 --seconds 12 --warmup 3 --modes calc33 calc10 static audio
```

Script in đường dẫn kết quả vào đầu phiên chạy. Dùng đường dẫn đó thay cho `run-xxxxxxxx` bên dưới. Nếu đang dùng bộ đo tách riêng trong gói ZIP của báo cáo, trỏ lệnh Python tới `compare.py` và `summarize.py` trong thư mục giải nén.

```powershell
python benchmarks/summarize.py target/bench/run-xxxxxxxx
```

- `environment.txt` ghi thông tin máy, thời lượng và SHA-256 của chương trình được đo.
- `samples.csv` chứa mỗi lần mở ứng dụng trên một dòng. `summary.csv` ghi trung vị theo cấu hình và khoảng dao động.
- Từng lượt có 3 giây ổn định sau khi hiện đủ cửa sổ và 12 giây đo, lấy mẫu bộ nhớ khoảng 250 ms một lần. Đảo thứ tự ứng dụng theo vòng và cấu hình. Rainmeter chạy với `HardwareAcceleration=0`.
- Để đo riêng thời gian cập nhật và vẽ 75 cột của RWidget, chạy `cargo test --release --locked profile_frames -- --ignored --nocapture`. Bài này làm nóng 50 khung hình và đo 1.000 khung tiếp theo trong bộ nhớ. Nó không tính thời gian chờ, xử lý âm thanh hay chuyển ảnh sang desktop.

## Phạm vi phép đo

| Cấu hình | Tải |
| --- | --- |
| `static` | Sáu tệp INI gốc hiển thị giờ, ngày, CPU, RAM, swap và ổ C, cập nhật mỗi giây. |
| `calc33`, `calc10` | Thêm 75 cột chuyển động, chu kỳ yêu cầu 33 hoặc 10 ms. Dùng 101 tín hiệu sin theo Counter, giữ phép làm mượt của skin, làm tròn khoảng cách và chiều rộng cột thành 6 px để giảm sai lệch. |
| `audio` | Dùng AudioLevel ở đầu ra Windows, không ghi âm. RWidget làm tròn FFTSize từ 3.072 lên 4.096. Âm thanh và độ nhạy khác nhau nên chỉ dùng bài này để tham khảo. |

Bộ đo dùng các phần chung của Flat Blue. Không chạy Lua, không dùng màu ảnh bìa, thời tiết hay nút nguồn. Bố cục và phông chữ có thể khác nhau giữa hai ứng dụng. Cửa sổ phổ mô phỏng rộng 900 px. Hai mốc [Counter](https://docs.rainmeter.net/manual/measures/calc/) cách nhau 140 hoặc 235 chu kỳ được nhận biết qua thay đổi chiều cao cửa sổ RWidget và log Rainmeter. Cơ chế này đo **nhịp cập nhật skin**, không đo FPS xuất ra màn hình. Tốc độ được ước lượng giữa hai mốc, không phải trên toàn bộ 12 giây.

`mcycles_s` tính từ chênh lệch [QueryProcessCycleTime](https://learn.microsoft.com/en-us/windows/win32/api/realtimeapiset/nf-realtimeapiset-queryprocesscycletime) chia thời gian đo và một triệu. Chỉ số này phụ thuộc vào máy và tải nền. `per_update` là triệu chu kỳ CPU cho cả tiến trình trên mỗi lần cập nhật phổ. Hai cột `cpu_pct` và `cpu_ms_s` lấy từ GetProcessTimes có nhiều giá trị bằng 0 ở tải thấp nên không dùng để xếp hạng.

`ws_mib` là [bộ nhớ thường trú](https://learn.microsoft.com/en-us/windows/win32/api/psapi/ns-psapi-process_memory_counters_ex), gồm cả trang dùng chung. `private_mib` là dung lượng bộ nhớ riêng mà Windows đã cam kết. Không cộng hai số này. `startup_ms` tính từ lúc tạo tiến trình đến khi thấy đủ cửa sổ, chịu ảnh hưởng của bộ nhớ đệm. `audio_active_pct` ước tính tỷ lệ mẫu vượt ngưỡng năng lượng trong phổ. Phép đo không tính GPU, DWM hay điện năng.
