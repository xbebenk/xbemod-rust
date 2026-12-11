Taruh template crop PNG (skala 1.0, 1080x760) dari area `problem_crop_rect` di sini:
- update.png (atau update_*.png)           -> ProblemKind::Update (HALTS bot, NEVER taps Update)
- another_device.png (another_device_*.png)-> ProblemKind::AnotherDevice (tunggu 5 menit lalu reconnect)
- anyone_there.png (anyone_there_*.png)    -> ProblemKind::AnyoneThere (didiarkan / no tap)
- connection_lost.png                      -> ProblemKind::ConnectionLost (tap reconnect)
- out_of_sync.png                          -> ProblemKind::OutOfSync (tap reconnect)
- reload.png / try_again.png               -> ProblemKind::Dismissible (tap reconnect)

Saat popup Problem muncul dan masih Unknown, raw/crop/overlay disimpan otomatis ke Logs/problem_crops/.