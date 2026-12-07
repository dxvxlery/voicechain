// Generated from crates/chainstate (schema.rs): run its tests with UPDATE_SCHEMA=1 to refresh. Do not edit.
window.VC_SCHEMA = {
  "bandRanges": {
    "eq": {
      "f": [
        20.0,
        20000.0
      ],
      "g": [
        -18.0,
        18.0
      ],
      "q": [
        0.30000001192092896,
        10.0
      ]
    },
    "mb": {
      "att": [
        0.10000000149011612,
        200.0
      ],
      "makeup": [
        -12.0,
        24.0
      ],
      "ratio": [
        1.0,
        20.0
      ],
      "rel": [
        10.0,
        2000.0
      ],
      "thr": [
        -60.0,
        0.0
      ]
    },
    "res": {
      "f": [
        40.0,
        18000.0
      ],
      "q": [
        1.0,
        20.0
      ]
    }
  },
  "chainPresets": [
    {
      "chain": {
        "breath": {
          "amt": 50.0,
          "enabled": false,
          "sens": 50.0
        },
        "comp": {
          "att": 5.0,
          "autorel": 50.0,
          "enabled": true,
          "knee": 6.0,
          "makeup": 8.800000190734863,
          "mix": 100.0,
          "ratio": 4.5,
          "rel": 120.0,
          "schpf": 100.0,
          "thr": -22.5
        },
        "deess": {
          "att": 0.5,
          "auto": false,
          "det": "level",
          "enabled": true,
          "freq": 6500.0,
          "range": -6.750000476837158,
          "rel": 60.0,
          "share": -10.0,
          "thr": -23.25,
          "width": 1.0
        },
        "eq": {
          "bands": [
            {
              "f": 120.0,
              "g": -0.44999998807907104,
              "on": true,
              "q": 0.699999988079071
            },
            {
              "f": 300.0,
              "g": -2.0,
              "on": true,
              "q": 1.2000000476837158
            },
            {
              "f": 3500.0,
              "g": 0.8999999761581421,
              "on": true,
              "q": 1.0
            },
            {
              "f": 10000.0,
              "g": 0.75,
              "on": true,
              "q": 0.699999988079071
            }
          ],
          "enabled": true
        },
        "exc": {
          "drive": 30.0,
          "enabled": false,
          "freq": 5000.0,
          "mix": 25.0,
          "mode": "tube"
        },
        "gate": {
          "att": 0.5,
          "auto": false,
          "enabled": true,
          "hold": 60.0,
          "margin": 10.0,
          "range": -26.0,
          "rel": 150.0,
          "thr": -60.0
        },
        "hpf": {
          "enabled": true,
          "freq": 80.0,
          "slope": 18
        },
        "lev": {
          "enabled": false,
          "floor": -50.0,
          "range": 9.0,
          "speed": 40.0,
          "target": -20.0
        },
        "lim": {
          "ceil": -1.0,
          "clip": false,
          "enabled": true,
          "hold": 10.0,
          "look": 0.0,
          "rel": 50.0,
          "tp": true
        },
        "mb": {
          "bands": [
            {
              "att": 10.0,
              "makeup": 0.0,
              "on": true,
              "ratio": 2.5,
              "rel": 150.0,
              "thr": -20.0
            },
            {
              "att": 10.0,
              "makeup": 0.0,
              "on": true,
              "ratio": 2.5,
              "rel": 150.0,
              "thr": -20.0
            },
            {
              "att": 10.0,
              "makeup": 0.0,
              "on": true,
              "ratio": 2.5,
              "rel": 150.0,
              "thr": -20.0
            },
            {
              "att": 10.0,
              "makeup": 0.0,
              "on": true,
              "ratio": 2.5,
              "rel": 150.0,
              "thr": -20.0
            },
            {
              "att": 10.0,
              "makeup": 0.0,
              "on": true,
              "ratio": 2.5,
              "rel": 150.0,
              "thr": -20.0
            },
            {
              "att": 10.0,
              "makeup": 0.0,
              "on": true,
              "ratio": 2.5,
              "rel": 150.0,
              "thr": -20.0
            }
          ],
          "count": 4,
          "det": "peak",
          "enabled": false,
          "link": 0.0,
          "mix": 100.0,
          "out": 0.0,
          "up": 0.0,
          "upgate": -60.0,
          "upthr": -40.0,
          "xo": [
            200.0,
            1000.0,
            5000.0,
            10000.0,
            14000.0
          ]
        },
        "mic": {
          "enabled": false,
          "model": "none",
          "proximity": 0.0,
          "room": "neutral",
          "strength": 100.0
        },
        "nr": {
          "ai": 0.0,
          "amt": 45.0,
          "enabled": true,
          "post": false,
          "sens": 50.0
        },
        "ny": {
          "blend": 30.0,
          "drive": 50.0,
          "enabled": false,
          "speed": 50.0,
          "tone": 40.0
        },
        "post_tone": false,
        "res": {
          "auto": false,
          "bands": [
            {
              "f": 250.0,
              "on": false,
              "q": 6.0
            },
            {
              "f": 450.0,
              "on": false,
              "q": 6.0
            },
            {
              "f": 800.0,
              "on": false,
              "q": 6.0
            },
            {
              "f": 1500.0,
              "on": false,
              "q": 6.0
            },
            {
              "f": 2800.0,
              "on": false,
              "q": 6.0
            },
            {
              "f": 4500.0,
              "on": false,
              "q": 6.0
            }
          ],
          "depth": 6.0,
          "enabled": false,
          "sens": 50.0,
          "speed": 50.0
        },
        "sat": {
          "drive": 15.0,
          "enabled": true,
          "mix": 37.5,
          "mode": "tape",
          "tone": 0.0
        }
      },
      "description": "Чистый ровный голос для видео и курсов",
      "name": "Озвучка"
    },
    {
      "chain": {
        "breath": {
          "amt": 50.0,
          "enabled": false,
          "sens": 50.0
        },
        "comp": {
          "att": 5.0,
          "autorel": 50.0,
          "enabled": true,
          "knee": 6.0,
          "makeup": 10.300000190734863,
          "mix": 100.0,
          "ratio": 5.099999904632568,
          "rel": 120.0,
          "schpf": 100.0,
          "thr": -25.5
        },
        "deess": {
          "att": 0.5,
          "auto": false,
          "det": "level",
          "enabled": true,
          "freq": 6500.0,
          "range": -6.0,
          "rel": 60.0,
          "share": -10.0,
          "thr": -22.0,
          "width": 1.0
        },
        "eq": {
          "bands": [
            {
              "f": 120.0,
              "g": -0.5999999642372131,
              "on": true,
              "q": 0.699999988079071
            },
            {
              "f": 300.0,
              "g": -2.0,
              "on": true,
              "q": 1.2000000476837158
            },
            {
              "f": 3500.0,
              "g": 1.1999999284744263,
              "on": true,
              "q": 1.0
            },
            {
              "f": 10000.0,
              "g": 1.0,
              "on": true,
              "q": 0.699999988079071
            }
          ],
          "enabled": true
        },
        "exc": {
          "drive": 30.0,
          "enabled": false,
          "freq": 5000.0,
          "mix": 25.0,
          "mode": "tube"
        },
        "gate": {
          "att": 0.5,
          "auto": false,
          "enabled": true,
          "hold": 60.0,
          "margin": 10.0,
          "range": -32.0,
          "rel": 150.0,
          "thr": -52.5
        },
        "hpf": {
          "enabled": true,
          "freq": 80.0,
          "slope": 18
        },
        "lev": {
          "enabled": false,
          "floor": -50.0,
          "range": 9.0,
          "speed": 40.0,
          "target": -20.0
        },
        "lim": {
          "ceil": -1.0,
          "clip": false,
          "enabled": true,
          "hold": 10.0,
          "look": 0.0,
          "rel": 50.0,
          "tp": true
        },
        "mb": {
          "bands": [
            {
              "att": 10.0,
              "makeup": 0.0,
              "on": true,
              "ratio": 2.5,
              "rel": 150.0,
              "thr": -20.0
            },
            {
              "att": 10.0,
              "makeup": 0.0,
              "on": true,
              "ratio": 2.5,
              "rel": 150.0,
              "thr": -20.0
            },
            {
              "att": 10.0,
              "makeup": 0.0,
              "on": true,
              "ratio": 2.5,
              "rel": 150.0,
              "thr": -20.0
            },
            {
              "att": 10.0,
              "makeup": 0.0,
              "on": true,
              "ratio": 2.5,
              "rel": 150.0,
              "thr": -20.0
            },
            {
              "att": 10.0,
              "makeup": 0.0,
              "on": true,
              "ratio": 2.5,
              "rel": 150.0,
              "thr": -20.0
            },
            {
              "att": 10.0,
              "makeup": 0.0,
              "on": true,
              "ratio": 2.5,
              "rel": 150.0,
              "thr": -20.0
            }
          ],
          "count": 4,
          "det": "peak",
          "enabled": false,
          "link": 0.0,
          "mix": 100.0,
          "out": 0.0,
          "up": 0.0,
          "upgate": -60.0,
          "upthr": -40.0,
          "xo": [
            200.0,
            1000.0,
            5000.0,
            10000.0,
            14000.0
          ]
        },
        "mic": {
          "enabled": false,
          "model": "none",
          "proximity": 0.0,
          "room": "neutral",
          "strength": 100.0
        },
        "nr": {
          "ai": 0.0,
          "amt": 60.0,
          "enabled": true,
          "post": false,
          "sens": 50.0
        },
        "ny": {
          "blend": 30.0,
          "drive": 50.0,
          "enabled": false,
          "speed": 50.0,
          "tone": 40.0
        },
        "post_tone": false,
        "res": {
          "auto": false,
          "bands": [
            {
              "f": 250.0,
              "on": false,
              "q": 6.0
            },
            {
              "f": 450.0,
              "on": false,
              "q": 6.0
            },
            {
              "f": 800.0,
              "on": false,
              "q": 6.0
            },
            {
              "f": 1500.0,
              "on": false,
              "q": 6.0
            },
            {
              "f": 2800.0,
              "on": false,
              "q": 6.0
            },
            {
              "f": 4500.0,
              "on": false,
              "q": 6.0
            }
          ],
          "depth": 6.0,
          "enabled": false,
          "sens": 50.0,
          "speed": 50.0
        },
        "sat": {
          "drive": 10.0,
          "enabled": true,
          "mix": 35.0,
          "mode": "tape",
          "tone": 0.0
        }
      },
      "description": "Сильный шумодав, ничего лишнего в эфире",
      "name": "Стрим"
    },
    {
      "chain": {
        "breath": {
          "amt": 50.0,
          "enabled": false,
          "sens": 50.0
        },
        "comp": {
          "att": 5.0,
          "autorel": 50.0,
          "enabled": true,
          "knee": 6.0,
          "makeup": 9.5,
          "mix": 100.0,
          "ratio": 4.800000190734863,
          "rel": 120.0,
          "schpf": 100.0,
          "thr": -24.0
        },
        "deess": {
          "att": 0.5,
          "auto": false,
          "det": "level",
          "enabled": true,
          "freq": 6500.0,
          "range": -5.25,
          "rel": 60.0,
          "share": -10.0,
          "thr": -20.75,
          "width": 1.0
        },
        "eq": {
          "bands": [
            {
              "f": 120.0,
              "g": -0.14999999105930328,
              "on": true,
              "q": 0.699999988079071
            },
            {
              "f": 300.0,
              "g": -2.0,
              "on": true,
              "q": 1.2000000476837158
            },
            {
              "f": 3500.0,
              "g": 0.29999998211860657,
              "on": true,
              "q": 1.0
            },
            {
              "f": 10000.0,
              "g": 0.25,
              "on": true,
              "q": 0.699999988079071
            }
          ],
          "enabled": true
        },
        "exc": {
          "drive": 30.0,
          "enabled": false,
          "freq": 5000.0,
          "mix": 25.0,
          "mode": "tube"
        },
        "gate": {
          "att": 0.5,
          "auto": false,
          "enabled": true,
          "hold": 60.0,
          "margin": 10.0,
          "range": -22.0,
          "rel": 150.0,
          "thr": -65.0
        },
        "hpf": {
          "enabled": true,
          "freq": 80.0,
          "slope": 18
        },
        "lev": {
          "enabled": false,
          "floor": -50.0,
          "range": 9.0,
          "speed": 40.0,
          "target": -20.0
        },
        "lim": {
          "ceil": -1.0,
          "clip": false,
          "enabled": true,
          "hold": 10.0,
          "look": 0.0,
          "rel": 50.0,
          "tp": true
        },
        "mb": {
          "bands": [
            {
              "att": 10.0,
              "makeup": 0.0,
              "on": true,
              "ratio": 2.5,
              "rel": 150.0,
              "thr": -20.0
            },
            {
              "att": 10.0,
              "makeup": 0.0,
              "on": true,
              "ratio": 2.5,
              "rel": 150.0,
              "thr": -20.0
            },
            {
              "att": 10.0,
              "makeup": 0.0,
              "on": true,
              "ratio": 2.5,
              "rel": 150.0,
              "thr": -20.0
            },
            {
              "att": 10.0,
              "makeup": 0.0,
              "on": true,
              "ratio": 2.5,
              "rel": 150.0,
              "thr": -20.0
            },
            {
              "att": 10.0,
              "makeup": 0.0,
              "on": true,
              "ratio": 2.5,
              "rel": 150.0,
              "thr": -20.0
            },
            {
              "att": 10.0,
              "makeup": 0.0,
              "on": true,
              "ratio": 2.5,
              "rel": 150.0,
              "thr": -20.0
            }
          ],
          "count": 4,
          "det": "peak",
          "enabled": false,
          "link": 0.0,
          "mix": 100.0,
          "out": 0.0,
          "up": 0.0,
          "upgate": -60.0,
          "upthr": -40.0,
          "xo": [
            200.0,
            1000.0,
            5000.0,
            10000.0,
            14000.0
          ]
        },
        "mic": {
          "enabled": false,
          "model": "none",
          "proximity": 0.0,
          "room": "neutral",
          "strength": 100.0
        },
        "nr": {
          "ai": 0.0,
          "amt": 40.0,
          "enabled": true,
          "post": false,
          "sens": 50.0
        },
        "ny": {
          "blend": 30.0,
          "drive": 50.0,
          "enabled": false,
          "speed": 50.0,
          "tone": 40.0
        },
        "post_tone": false,
        "res": {
          "auto": false,
          "bands": [
            {
              "f": 250.0,
              "on": false,
              "q": 6.0
            },
            {
              "f": 450.0,
              "on": false,
              "q": 6.0
            },
            {
              "f": 800.0,
              "on": false,
              "q": 6.0
            },
            {
              "f": 1500.0,
              "on": false,
              "q": 6.0
            },
            {
              "f": 2800.0,
              "on": false,
              "q": 6.0
            },
            {
              "f": 4500.0,
              "on": false,
              "q": 6.0
            }
          ],
          "depth": 6.0,
          "enabled": false,
          "sens": 50.0,
          "speed": 50.0
        },
        "sat": {
          "drive": 35.0,
          "enabled": true,
          "mix": 47.5,
          "mode": "tape",
          "tone": 0.0
        }
      },
      "description": "Тёплый плотный «радийный» голос",
      "name": "Подкаст"
    },
    {
      "chain": {
        "breath": {
          "amt": 50.0,
          "enabled": false,
          "sens": 50.0
        },
        "comp": {
          "att": 5.0,
          "autorel": 50.0,
          "enabled": true,
          "knee": 6.0,
          "makeup": 7.300000190734863,
          "mix": 100.0,
          "ratio": 3.9000000953674316,
          "rel": 120.0,
          "schpf": 100.0,
          "thr": -19.5
        },
        "deess": {
          "att": 0.5,
          "auto": false,
          "det": "level",
          "enabled": true,
          "freq": 6500.0,
          "range": -7.500000476837158,
          "rel": 60.0,
          "share": -10.0,
          "thr": -24.5,
          "width": 1.0
        },
        "eq": {
          "bands": [
            {
              "f": 120.0,
              "g": -0.75,
              "on": true,
              "q": 0.699999988079071
            },
            {
              "f": 300.0,
              "g": -2.0,
              "on": true,
              "q": 1.2000000476837158
            },
            {
              "f": 3500.0,
              "g": 1.5,
              "on": true,
              "q": 1.0
            },
            {
              "f": 10000.0,
              "g": 1.25,
              "on": true,
              "q": 0.699999988079071
            }
          ],
          "enabled": true
        },
        "exc": {
          "drive": 30.0,
          "enabled": false,
          "freq": 5000.0,
          "mix": 25.0,
          "mode": "tube"
        },
        "gate": {
          "att": 0.5,
          "auto": false,
          "enabled": true,
          "hold": 60.0,
          "margin": 10.0,
          "range": -16.0,
          "rel": 150.0,
          "thr": -72.5
        },
        "hpf": {
          "enabled": true,
          "freq": 80.0,
          "slope": 18
        },
        "lev": {
          "enabled": false,
          "floor": -50.0,
          "range": 9.0,
          "speed": 40.0,
          "target": -20.0
        },
        "lim": {
          "ceil": -1.0,
          "clip": false,
          "enabled": true,
          "hold": 10.0,
          "look": 0.0,
          "rel": 50.0,
          "tp": true
        },
        "mb": {
          "bands": [
            {
              "att": 10.0,
              "makeup": 0.0,
              "on": true,
              "ratio": 2.5,
              "rel": 150.0,
              "thr": -20.0
            },
            {
              "att": 10.0,
              "makeup": 0.0,
              "on": true,
              "ratio": 2.5,
              "rel": 150.0,
              "thr": -20.0
            },
            {
              "att": 10.0,
              "makeup": 0.0,
              "on": true,
              "ratio": 2.5,
              "rel": 150.0,
              "thr": -20.0
            },
            {
              "att": 10.0,
              "makeup": 0.0,
              "on": true,
              "ratio": 2.5,
              "rel": 150.0,
              "thr": -20.0
            },
            {
              "att": 10.0,
              "makeup": 0.0,
              "on": true,
              "ratio": 2.5,
              "rel": 150.0,
              "thr": -20.0
            },
            {
              "att": 10.0,
              "makeup": 0.0,
              "on": true,
              "ratio": 2.5,
              "rel": 150.0,
              "thr": -20.0
            }
          ],
          "count": 4,
          "det": "peak",
          "enabled": false,
          "link": 0.0,
          "mix": 100.0,
          "out": 0.0,
          "up": 0.0,
          "upgate": -60.0,
          "upthr": -40.0,
          "xo": [
            200.0,
            1000.0,
            5000.0,
            10000.0,
            14000.0
          ]
        },
        "mic": {
          "enabled": false,
          "model": "none",
          "proximity": 0.0,
          "room": "neutral",
          "strength": 100.0
        },
        "nr": {
          "ai": 0.0,
          "amt": 25.0,
          "enabled": true,
          "post": false,
          "sens": 50.0
        },
        "ny": {
          "blend": 30.0,
          "drive": 50.0,
          "enabled": false,
          "speed": 50.0,
          "tone": 40.0
        },
        "post_tone": false,
        "res": {
          "auto": false,
          "bands": [
            {
              "f": 250.0,
              "on": false,
              "q": 6.0
            },
            {
              "f": 450.0,
              "on": false,
              "q": 6.0
            },
            {
              "f": 800.0,
              "on": false,
              "q": 6.0
            },
            {
              "f": 1500.0,
              "on": false,
              "q": 6.0
            },
            {
              "f": 2800.0,
              "on": false,
              "q": 6.0
            },
            {
              "f": 4500.0,
              "on": false,
              "q": 6.0
            }
          ],
          "depth": 6.0,
          "enabled": false,
          "sens": 50.0,
          "speed": 50.0
        },
        "sat": {
          "drive": 20.0,
          "enabled": true,
          "mix": 40.0,
          "mode": "tape",
          "tone": 0.0
        }
      },
      "description": "Мягкий гейт, больше воздуха для пения",
      "name": "Вокал"
    },
    {
      "chain": {
        "breath": {
          "amt": 50.0,
          "enabled": false,
          "sens": 50.0
        },
        "comp": {
          "att": 5.0,
          "autorel": 50.0,
          "enabled": true,
          "knee": 6.0,
          "makeup": 8.0,
          "mix": 100.0,
          "ratio": 4.199999809265137,
          "rel": 120.0,
          "schpf": 100.0,
          "thr": -21.0
        },
        "deess": {
          "att": 0.5,
          "auto": false,
          "det": "level",
          "enabled": true,
          "freq": 6500.0,
          "range": -4.5,
          "rel": 60.0,
          "share": -10.0,
          "thr": -19.5,
          "width": 1.0
        },
        "eq": {
          "bands": [
            {
              "f": 120.0,
              "g": -0.8999999761581421,
              "on": true,
              "q": 0.699999988079071
            },
            {
              "f": 300.0,
              "g": -2.0,
              "on": true,
              "q": 1.2000000476837158
            },
            {
              "f": 3500.0,
              "g": 1.7999999523162842,
              "on": true,
              "q": 1.0
            },
            {
              "f": 10000.0,
              "g": 1.5,
              "on": true,
              "q": 0.699999988079071
            }
          ],
          "enabled": true
        },
        "exc": {
          "drive": 30.0,
          "enabled": false,
          "freq": 5000.0,
          "mix": 25.0,
          "mode": "tube"
        },
        "gate": {
          "att": 0.5,
          "auto": false,
          "enabled": true,
          "hold": 60.0,
          "margin": 10.0,
          "range": -34.0,
          "rel": 150.0,
          "thr": -50.0
        },
        "hpf": {
          "enabled": true,
          "freq": 80.0,
          "slope": 18
        },
        "lev": {
          "enabled": false,
          "floor": -50.0,
          "range": 9.0,
          "speed": 40.0,
          "target": -20.0
        },
        "lim": {
          "ceil": -1.0,
          "clip": false,
          "enabled": true,
          "hold": 10.0,
          "look": 0.0,
          "rel": 50.0,
          "tp": true
        },
        "mb": {
          "bands": [
            {
              "att": 10.0,
              "makeup": 0.0,
              "on": true,
              "ratio": 2.5,
              "rel": 150.0,
              "thr": -20.0
            },
            {
              "att": 10.0,
              "makeup": 0.0,
              "on": true,
              "ratio": 2.5,
              "rel": 150.0,
              "thr": -20.0
            },
            {
              "att": 10.0,
              "makeup": 0.0,
              "on": true,
              "ratio": 2.5,
              "rel": 150.0,
              "thr": -20.0
            },
            {
              "att": 10.0,
              "makeup": 0.0,
              "on": true,
              "ratio": 2.5,
              "rel": 150.0,
              "thr": -20.0
            },
            {
              "att": 10.0,
              "makeup": 0.0,
              "on": true,
              "ratio": 2.5,
              "rel": 150.0,
              "thr": -20.0
            },
            {
              "att": 10.0,
              "makeup": 0.0,
              "on": true,
              "ratio": 2.5,
              "rel": 150.0,
              "thr": -20.0
            }
          ],
          "count": 4,
          "det": "peak",
          "enabled": false,
          "link": 0.0,
          "mix": 100.0,
          "out": 0.0,
          "up": 0.0,
          "upgate": -60.0,
          "upthr": -40.0,
          "xo": [
            200.0,
            1000.0,
            5000.0,
            10000.0,
            14000.0
          ]
        },
        "mic": {
          "enabled": false,
          "model": "none",
          "proximity": 0.0,
          "room": "neutral",
          "strength": 100.0
        },
        "nr": {
          "ai": 0.0,
          "amt": 70.0,
          "enabled": true,
          "post": false,
          "sens": 50.0
        },
        "ny": {
          "blend": 30.0,
          "drive": 50.0,
          "enabled": false,
          "speed": 50.0,
          "tone": 40.0
        },
        "post_tone": false,
        "res": {
          "auto": false,
          "bands": [
            {
              "f": 250.0,
              "on": false,
              "q": 6.0
            },
            {
              "f": 450.0,
              "on": false,
              "q": 6.0
            },
            {
              "f": 800.0,
              "on": false,
              "q": 6.0
            },
            {
              "f": 1500.0,
              "on": false,
              "q": 6.0
            },
            {
              "f": 2800.0,
              "on": false,
              "q": 6.0
            },
            {
              "f": 4500.0,
              "on": false,
              "q": 6.0
            }
          ],
          "depth": 6.0,
          "enabled": false,
          "sens": 50.0,
          "speed": 50.0
        },
        "sat": {
          "drive": 0.0,
          "enabled": false,
          "mix": 30.0,
          "mode": "tape",
          "tone": 0.0
        }
      },
      "description": "Максимум разборчивости, минимум фона",
      "name": "Созвон"
    },
    {
      "chain": {
        "breath": {
          "amt": 50.0,
          "enabled": false,
          "sens": 50.0
        },
        "comp": {
          "att": 5.0,
          "autorel": 50.0,
          "enabled": false,
          "knee": 6.0,
          "makeup": 4.0,
          "mix": 100.0,
          "ratio": 3.0,
          "rel": 120.0,
          "schpf": 100.0,
          "thr": -22.0
        },
        "deess": {
          "att": 100.0,
          "auto": false,
          "det": "level",
          "enabled": true,
          "freq": 5070.0,
          "range": -24.0,
          "rel": 10.0,
          "share": -10.0,
          "thr": -37.0,
          "width": 1.5
        },
        "eq": {
          "bands": [
            {
              "f": 137.0,
              "g": 7.699999809265137,
              "on": true,
              "q": 0.7799999713897705
            },
            {
              "f": 260.0,
              "g": -3.700000047683716,
              "on": true,
              "q": 2.0
            },
            {
              "f": 20000.0,
              "g": 4.699999809265137,
              "on": true,
              "q": 1.4700000286102295
            },
            {
              "f": 5270.0,
              "g": 5.199999809265137,
              "on": true,
              "q": 0.6499999761581421
            }
          ],
          "enabled": true
        },
        "exc": {
          "drive": 30.0,
          "enabled": true,
          "freq": 3500.0,
          "mix": 8.0,
          "mode": "tube"
        },
        "gate": {
          "att": 0.5,
          "auto": false,
          "enabled": false,
          "hold": 60.0,
          "margin": 10.0,
          "range": -24.0,
          "rel": 150.0,
          "thr": -50.0
        },
        "hpf": {
          "enabled": true,
          "freq": 84.0,
          "slope": 24
        },
        "lev": {
          "enabled": false,
          "floor": -50.0,
          "range": 9.0,
          "speed": 40.0,
          "target": -20.0
        },
        "lim": {
          "ceil": -0.5,
          "clip": false,
          "enabled": true,
          "hold": 10.0,
          "look": 7.0,
          "rel": 65.0,
          "tp": true
        },
        "mb": {
          "bands": [
            {
              "att": 2.0,
              "makeup": 0.0,
              "on": true,
              "ratio": 2.299999952316284,
              "rel": 30.0,
              "thr": -39.5
            },
            {
              "att": 2.5,
              "makeup": 0.0,
              "on": true,
              "ratio": 2.5999999046325684,
              "rel": 30.0,
              "thr": -38.0
            },
            {
              "att": 1.5,
              "makeup": 0.0,
              "on": true,
              "ratio": 2.5999999046325684,
              "rel": 30.0,
              "thr": -44.0
            },
            {
              "att": 1.5,
              "makeup": 0.0,
              "on": true,
              "ratio": 3.200000047683716,
              "rel": 30.0,
              "thr": -43.5
            },
            {
              "att": 10.0,
              "makeup": 0.0,
              "on": true,
              "ratio": 2.5,
              "rel": 150.0,
              "thr": -20.0
            },
            {
              "att": 10.0,
              "makeup": 0.0,
              "on": true,
              "ratio": 2.5,
              "rel": 150.0,
              "thr": -20.0
            }
          ],
          "count": 4,
          "det": "rms",
          "enabled": true,
          "link": 0.0,
          "mix": 100.0,
          "out": 14.699999809265137,
          "up": 0.0,
          "upgate": -60.0,
          "upthr": -40.0,
          "xo": [
            71.0,
            2000.0,
            10000.0,
            12500.0,
            15625.0
          ]
        },
        "mic": {
          "enabled": false,
          "model": "none",
          "proximity": 0.0,
          "room": "neutral",
          "strength": 100.0
        },
        "nr": {
          "ai": 0.0,
          "amt": 86.0,
          "enabled": true,
          "post": true,
          "sens": 50.0
        },
        "ny": {
          "blend": 30.0,
          "drive": 50.0,
          "enabled": false,
          "speed": 50.0,
          "tone": 40.0
        },
        "post_tone": true,
        "res": {
          "auto": false,
          "bands": [
            {
              "f": 250.0,
              "on": false,
              "q": 6.0
            },
            {
              "f": 450.0,
              "on": false,
              "q": 6.0
            },
            {
              "f": 800.0,
              "on": false,
              "q": 6.0
            },
            {
              "f": 1500.0,
              "on": false,
              "q": 6.0
            },
            {
              "f": 2800.0,
              "on": false,
              "q": 6.0
            },
            {
              "f": 4500.0,
              "on": false,
              "q": 6.0
            }
          ],
          "depth": 6.0,
          "enabled": false,
          "sens": 50.0,
          "speed": 50.0
        },
        "sat": {
          "drive": 20.0,
          "enabled": false,
          "mix": 50.0,
          "mode": "tape",
          "tone": 0.0
        }
      },
      "description": "Плотный эфирный баритон: мультибенд, затем EQ и де-эссер — как в стойке «голос диктора»",
      "name": "Радио-диктор (как в Audition)"
    }
  ],
  "defaults": {
    "breath": {
      "amt": 50.0,
      "enabled": false,
      "sens": 50.0
    },
    "comp": {
      "att": 5.0,
      "autorel": 50.0,
      "enabled": true,
      "knee": 6.0,
      "makeup": 4.0,
      "mix": 100.0,
      "ratio": 3.0,
      "rel": 120.0,
      "schpf": 100.0,
      "thr": -22.0
    },
    "deess": {
      "att": 0.5,
      "auto": false,
      "det": "level",
      "enabled": true,
      "freq": 6500.0,
      "range": -6.0,
      "rel": 60.0,
      "share": -10.0,
      "thr": -24.0,
      "width": 1.0
    },
    "eq": {
      "bands": [
        {
          "f": 120.0,
          "g": 0.0,
          "on": true,
          "q": 0.699999988079071
        },
        {
          "f": 300.0,
          "g": -2.0,
          "on": true,
          "q": 1.2000000476837158
        },
        {
          "f": 3500.0,
          "g": 2.0,
          "on": true,
          "q": 1.0
        },
        {
          "f": 10000.0,
          "g": 1.5,
          "on": true,
          "q": 0.699999988079071
        }
      ],
      "enabled": true
    },
    "exc": {
      "drive": 30.0,
      "enabled": false,
      "freq": 5000.0,
      "mix": 25.0,
      "mode": "tube"
    },
    "gate": {
      "att": 0.5,
      "auto": false,
      "enabled": true,
      "hold": 60.0,
      "margin": 10.0,
      "range": -24.0,
      "rel": 150.0,
      "thr": -50.0
    },
    "hpf": {
      "enabled": true,
      "freq": 80.0,
      "slope": 18
    },
    "lev": {
      "enabled": false,
      "floor": -50.0,
      "range": 9.0,
      "speed": 40.0,
      "target": -20.0
    },
    "lim": {
      "ceil": -1.0,
      "clip": false,
      "enabled": true,
      "hold": 10.0,
      "look": 0.0,
      "rel": 50.0,
      "tp": true
    },
    "mb": {
      "bands": [
        {
          "att": 10.0,
          "makeup": 0.0,
          "on": true,
          "ratio": 2.5,
          "rel": 150.0,
          "thr": -20.0
        },
        {
          "att": 10.0,
          "makeup": 0.0,
          "on": true,
          "ratio": 2.5,
          "rel": 150.0,
          "thr": -20.0
        },
        {
          "att": 10.0,
          "makeup": 0.0,
          "on": true,
          "ratio": 2.5,
          "rel": 150.0,
          "thr": -20.0
        },
        {
          "att": 10.0,
          "makeup": 0.0,
          "on": true,
          "ratio": 2.5,
          "rel": 150.0,
          "thr": -20.0
        },
        {
          "att": 10.0,
          "makeup": 0.0,
          "on": true,
          "ratio": 2.5,
          "rel": 150.0,
          "thr": -20.0
        },
        {
          "att": 10.0,
          "makeup": 0.0,
          "on": true,
          "ratio": 2.5,
          "rel": 150.0,
          "thr": -20.0
        }
      ],
      "count": 4,
      "det": "peak",
      "enabled": false,
      "link": 0.0,
      "mix": 100.0,
      "out": 0.0,
      "up": 0.0,
      "upgate": -60.0,
      "upthr": -40.0,
      "xo": [
        200.0,
        1000.0,
        5000.0,
        10000.0,
        14000.0
      ]
    },
    "mic": {
      "enabled": false,
      "model": "none",
      "proximity": 0.0,
      "room": "neutral",
      "strength": 100.0
    },
    "nr": {
      "ai": 0.0,
      "amt": 40.0,
      "enabled": true,
      "post": false,
      "sens": 50.0
    },
    "ny": {
      "blend": 30.0,
      "drive": 50.0,
      "enabled": false,
      "speed": 50.0,
      "tone": 40.0
    },
    "post_tone": false,
    "res": {
      "auto": false,
      "bands": [
        {
          "f": 250.0,
          "on": false,
          "q": 6.0
        },
        {
          "f": 450.0,
          "on": false,
          "q": 6.0
        },
        {
          "f": 800.0,
          "on": false,
          "q": 6.0
        },
        {
          "f": 1500.0,
          "on": false,
          "q": 6.0
        },
        {
          "f": 2800.0,
          "on": false,
          "q": 6.0
        },
        {
          "f": 4500.0,
          "on": false,
          "q": 6.0
        }
      ],
      "depth": 6.0,
      "enabled": false,
      "sens": 50.0,
      "speed": 50.0
    },
    "sat": {
      "drive": 20.0,
      "enabled": true,
      "mix": 50.0,
      "mode": "tape",
      "tone": 0.0
    }
  },
  "mbCrossovers": {
    "4": [
      200.0,
      1000.0,
      5000.0,
      10000.0,
      14000.0
    ],
    "5": [
      150.0,
      500.0,
      2000.0,
      6000.0,
      12000.0
    ],
    "6": [
      120.0,
      350.0,
      1000.0,
      3000.0,
      8000.0
    ]
  },
  "mbMaxBands": 6,
  "mbXoRange": [
    30.0,
    16000.0
  ],
  "micModels": [
    [
      "none",
      []
    ],
    [
      "sm7b",
      [
        [
          "hs",
          8000.0,
          2.5,
          0.699999988079071
        ],
        [
          "pk",
          200.0,
          -1.0,
          1.0
        ]
      ]
    ],
    [
      "sm58",
      [
        [
          "pk",
          5500.0,
          -2.5,
          1.5
        ],
        [
          "hs",
          10000.0,
          2.0,
          0.699999988079071
        ],
        [
          "ls",
          150.0,
          -1.5,
          0.699999988079071
        ]
      ]
    ],
    [
      "at2020",
      [
        [
          "pk",
          8500.0,
          -2.5,
          1.2000000476837158
        ],
        [
          "pk",
          3500.0,
          -1.0,
          1.5
        ]
      ]
    ],
    [
      "nt1",
      [
        [
          "pk",
          12000.0,
          -3.0,
          1.0
        ],
        [
          "pk",
          5000.0,
          -1.0,
          1.5
        ]
      ]
    ],
    [
      "podmic",
      [
        [
          "hs",
          9000.0,
          2.5,
          0.699999988079071
        ],
        [
          "pk",
          300.0,
          -1.5,
          1.0
        ]
      ]
    ],
    [
      "yeti",
      [
        [
          "pk",
          400.0,
          -2.0,
          1.0
        ],
        [
          "pk",
          6000.0,
          -2.0,
          1.5
        ],
        [
          "hs",
          11000.0,
          1.0,
          0.699999988079071
        ]
      ]
    ],
    [
      "quadcast",
      [
        [
          "pk",
          300.0,
          -2.0,
          1.0
        ],
        [
          "pk",
          4000.0,
          -1.5,
          1.5
        ],
        [
          "hs",
          10000.0,
          1.5,
          0.699999988079071
        ]
      ]
    ],
    [
      "budget",
      [
        [
          "pk",
          350.0,
          -2.5,
          1.0
        ],
        [
          "pk",
          3000.0,
          -2.0,
          2.0
        ],
        [
          "hs",
          10000.0,
          2.0,
          0.699999988079071
        ]
      ]
    ],
    [
      "headset",
      [
        [
          "ls",
          200.0,
          3.0,
          0.699999988079071
        ],
        [
          "pk",
          2500.0,
          -2.0,
          1.5
        ],
        [
          "hs",
          8000.0,
          -2.0,
          0.699999988079071
        ]
      ]
    ],
    [
      "laptop",
      [
        [
          "ls",
          250.0,
          4.0,
          0.699999988079071
        ],
        [
          "pk",
          1500.0,
          -2.5,
          1.0
        ],
        [
          "pk",
          4000.0,
          -1.5,
          1.5
        ]
      ]
    ]
  ],
  "micRooms": [
    [
      "neutral",
      []
    ],
    [
      "small",
      [
        [
          "pk",
          250.0,
          -2.5,
          1.2000000476837158
        ],
        [
          "pk",
          500.0,
          -1.5,
          1.399999976158142
        ]
      ]
    ],
    [
      "large",
      [
        [
          "pk",
          160.0,
          -2.0,
          1.0
        ],
        [
          "pk",
          800.0,
          -1.5,
          1.0
        ]
      ]
    ]
  ],
  "modulePresets": {
    "breath": [
      {
        "description": "Вдохи чуть тише, ничего не теряется",
        "name": "Мягко",
        "values": {
          "amt": 30,
          "sens": 40
        }
      },
      {
        "description": "Вдохи заметно тише, но голос живой",
        "name": "Стандарт",
        "values": {
          "amt": 50,
          "sens": 50
        }
      },
      {
        "description": "Почти убирает вдохи в дикторском тексте",
        "name": "Озвучка",
        "values": {
          "amt": 75,
          "sens": 60
        }
      },
      {
        "description": "Тише вдохи и шорохи между фразами",
        "name": "Подкаст",
        "values": {
          "amt": 60,
          "sens": 55
        }
      },
      {
        "description": "Бережно, не трогает тихие концы нот",
        "name": "Вокал",
        "values": {
          "amt": 40,
          "sens": 30
        }
      }
    ],
    "comp": [
      {
        "description": "Едва заметное выравнивание",
        "name": "Мягкий",
        "values": {
          "att": 10,
          "knee": 10,
          "makeup": 3,
          "mix": 100,
          "ratio": 2,
          "rel": 200,
          "thr": -18
        }
      },
      {
        "description": "Ровный голос для видео",
        "name": "Озвучка",
        "values": {
          "att": 5,
          "knee": 6,
          "makeup": 6,
          "mix": 100,
          "ratio": 3.5,
          "rel": 120,
          "thr": -24
        }
      },
      {
        "description": "Плотный громкий эфирный звук",
        "name": "Радио",
        "values": {
          "att": 2,
          "knee": 4,
          "makeup": 10,
          "mix": 100,
          "ratio": 6,
          "rel": 80,
          "thr": -30
        }
      },
      {
        "description": "Плотность без потери живости",
        "name": "Параллельный",
        "values": {
          "att": 1,
          "knee": 2,
          "makeup": 12,
          "mix": 40,
          "ratio": 10,
          "rel": 100,
          "thr": -36
        }
      }
    ],
    "deess": [
      {
        "description": "Чуть сглаживает шипящие",
        "name": "Мягко",
        "values": {
          "freq": 6500,
          "range": -4,
          "thr": -20
        }
      },
      {
        "description": "Шипящие ниже по частоте",
        "name": "Мужской",
        "values": {
          "freq": 5500,
          "range": -7,
          "thr": -26
        }
      },
      {
        "description": "Шипящие выше по частоте",
        "name": "Женский",
        "values": {
          "freq": 7500,
          "range": -7,
          "thr": -26
        }
      },
      {
        "description": "Очень резкий микрофон",
        "name": "Сильно",
        "values": {
          "freq": 6500,
          "range": -12,
          "thr": -34
        }
      }
    ],
    "eq": [
      {
        "description": "Без изменений тембра",
        "name": "Ровно",
        "values": {
          "bands": [
            {
              "f": 120.0,
              "g": 0.0,
              "on": true,
              "q": 0.699999988079071
            },
            {
              "f": 300.0,
              "g": 0.0,
              "on": true,
              "q": 1.2000000476837158
            },
            {
              "f": 3500.0,
              "g": 0.0,
              "on": true,
              "q": 1.0
            },
            {
              "f": 10000.0,
              "g": 0.0,
              "on": true,
              "q": 0.699999988079071
            }
          ]
        }
      },
      {
        "description": "Меньше каши, больше слов",
        "name": "Разборчивость",
        "values": {
          "bands": [
            {
              "f": 120.0,
              "g": -2.0,
              "on": true,
              "q": 0.699999988079071
            },
            {
              "f": 300.0,
              "g": -3.0,
              "on": true,
              "q": 1.2000000476837158
            },
            {
              "f": 3500.0,
              "g": 3.0,
              "on": true,
              "q": 1.0
            },
            {
              "f": 10000.0,
              "g": 1.5,
              "on": true,
              "q": 0.699999988079071
            }
          ]
        }
      },
      {
        "description": "Мягкий бархатный голос",
        "name": "Тёплый",
        "values": {
          "bands": [
            {
              "f": 120.0,
              "g": 2.0,
              "on": true,
              "q": 0.699999988079071
            },
            {
              "f": 300.0,
              "g": 0.0,
              "on": true,
              "q": 1.2000000476837158
            },
            {
              "f": 3000.0,
              "g": -1.0,
              "on": true,
              "q": 1.0
            },
            {
              "f": 10000.0,
              "g": -2.0,
              "on": true,
              "q": 0.699999988079071
            }
          ]
        }
      },
      {
        "description": "Если голос как из коробки",
        "name": "Убрать бубнение",
        "values": {
          "bands": [
            {
              "f": 120.0,
              "g": 0.0,
              "on": true,
              "q": 0.699999988079071
            },
            {
              "f": 350.0,
              "g": -5.0,
              "on": true,
              "q": 1.5
            },
            {
              "f": 3500.0,
              "g": 1.0,
              "on": true,
              "q": 1.0
            },
            {
              "f": 10000.0,
              "g": 0.0,
              "on": true,
              "q": 0.699999988079071
            }
          ]
        }
      },
      {
        "description": "Узкая полоса, как в эфире",
        "name": "Радио",
        "values": {
          "bands": [
            {
              "f": 200.0,
              "g": -8.0,
              "on": true,
              "q": 0.699999988079071
            },
            {
              "f": 1000.0,
              "g": 4.0,
              "on": true,
              "q": 0.800000011920929
            },
            {
              "f": 3000.0,
              "g": 3.0,
              "on": true,
              "q": 1.0
            },
            {
              "f": 6000.0,
              "g": -10.0,
              "on": true,
              "q": 0.699999988079071
            }
          ]
        }
      }
    ],
    "exc": [
      {
        "description": "Лёгкий блеск сверху",
        "name": "Чуть воздуха",
        "values": {
          "drive": 20,
          "freq": 8000,
          "mix": 15,
          "mode": "tube"
        }
      },
      {
        "description": "Согласные звучат чётче",
        "name": "Разборчивость",
        "values": {
          "drive": 30,
          "freq": 3500,
          "mix": 25,
          "mode": "tape"
        }
      },
      {
        "description": "Яркий плотный верх, как в эфире",
        "name": "Радио-диктор",
        "values": {
          "drive": 45,
          "freq": 5000,
          "mix": 30,
          "mode": "tube"
        }
      },
      {
        "description": "Мягкие чётные гармоники",
        "name": "Тёплый блеск",
        "values": {
          "drive": 35,
          "freq": 6000,
          "mix": 20,
          "mode": "tube"
        }
      },
      {
        "description": "Оживляет тёмный дешёвый микрофон",
        "name": "Глухой микрофон",
        "values": {
          "drive": 40,
          "freq": 2500,
          "mix": 40,
          "mode": "tape"
        }
      }
    ],
    "gate": [
      {
        "description": "Только слегка приглушает паузы",
        "name": "Мягкий",
        "values": {
          "att": 1,
          "hold": 80,
          "range": -12,
          "rel": 250,
          "thr": -60
        }
      },
      {
        "description": "Тихая комната, обычный микрофон",
        "name": "Стандарт",
        "values": {
          "att": 0.5,
          "hold": 60,
          "range": -24,
          "rel": 150,
          "thr": -50
        }
      },
      {
        "description": "Клавиатура, улица за окном",
        "name": "Шумная комната",
        "values": {
          "att": 0.3,
          "hold": 40,
          "range": -40,
          "rel": 100,
          "thr": -40
        }
      },
      {
        "description": "Не съедает тихие концы нот",
        "name": "Вокал",
        "values": {
          "att": 2,
          "hold": 120,
          "range": -10,
          "rel": 400,
          "thr": -65
        }
      }
    ],
    "hpf": [
      {
        "description": "Убрать 50 Гц и вибрации стойки",
        "name": "Только гул",
        "values": {
          "freq": 40,
          "slope": 24
        }
      },
      {
        "description": "Сохраняет низ голоса",
        "name": "Мужской голос",
        "values": {
          "freq": 70,
          "slope": 18
        }
      },
      {
        "description": "Чище низ, меньше бубнения",
        "name": "Женский голос",
        "values": {
          "freq": 110,
          "slope": 18
        }
      },
      {
        "description": "Эффект телефона и рации",
        "name": "Рация",
        "values": {
          "freq": 250,
          "slope": 24
        }
      }
    ],
    "lev": [
      {
        "description": "Медленно подравнивает громкость",
        "name": "Мягко",
        "values": {
          "floor": -50,
          "range": 6,
          "speed": 25,
          "target": -20
        }
      },
      {
        "description": "Ровный уровень от фразы к фразе",
        "name": "Озвучка",
        "values": {
          "floor": -48,
          "range": 9,
          "speed": 40,
          "target": -18
        }
      },
      {
        "description": "Тихий и громкий голос звучат одинаково",
        "name": "Подкаст",
        "values": {
          "floor": -50,
          "range": 12,
          "speed": 50,
          "target": -20
        }
      },
      {
        "description": "Быстро ловит, когда отходишь от микрофона",
        "name": "Стрим",
        "values": {
          "floor": -45,
          "range": 12,
          "speed": 70,
          "target": -18
        }
      },
      {
        "description": "Чуть-чуть, динамика пения остаётся",
        "name": "Вокал",
        "values": {
          "floor": -55,
          "range": 4,
          "speed": 15,
          "target": -22
        }
      }
    ],
    "lim": [
      {
        "description": "Только от случайных пиков",
        "name": "Страховка",
        "values": {
          "ceil": -1,
          "look": 0,
          "rel": 50
        }
      },
      {
        "description": "Запас для платформ",
        "name": "Стрим",
        "values": {
          "ceil": -2,
          "look": 0,
          "rel": 80
        }
      },
      {
        "description": "Максимум громкости",
        "name": "Громко",
        "values": {
          "ceil": -0.3,
          "look": 0.5,
          "rel": 20
        }
      },
      {
        "description": "Точнее ловит пики, +1 мс",
        "name": "Без перегрузов",
        "values": {
          "ceil": -1,
          "look": 1,
          "rel": 50
        }
      }
    ],
    "mb": [
      {
        "description": "Чуть ровнее во всех полосах",
        "name": "Мягко",
        "values": {
          "bands": [
            {
              "att": 15.0,
              "makeup": 1.0,
              "on": true,
              "ratio": 1.7999999523162842,
              "rel": 200.0,
              "thr": -24.0
            },
            {
              "att": 15.0,
              "makeup": 1.0,
              "on": true,
              "ratio": 1.7999999523162842,
              "rel": 200.0,
              "thr": -24.0
            },
            {
              "att": 15.0,
              "makeup": 1.0,
              "on": true,
              "ratio": 1.7999999523162842,
              "rel": 200.0,
              "thr": -24.0
            },
            {
              "att": 15.0,
              "makeup": 1.0,
              "on": true,
              "ratio": 1.7999999523162842,
              "rel": 200.0,
              "thr": -24.0
            },
            {
              "att": 10.0,
              "makeup": 0.0,
              "on": true,
              "ratio": 2.5,
              "rel": 150.0,
              "thr": -20.0
            },
            {
              "att": 10.0,
              "makeup": 0.0,
              "on": true,
              "ratio": 2.5,
              "rel": 150.0,
              "thr": -20.0
            }
          ],
          "count": 4,
          "mix": 100,
          "out": 0,
          "xo": [
            200.0,
            1000.0,
            5000.0,
            10000.0,
            14000.0
          ]
        }
      },
      {
        "description": "Голос ровный и «впереди»",
        "name": "Плотный голос",
        "values": {
          "bands": [
            {
              "att": 10.0,
              "makeup": 2.0,
              "on": true,
              "ratio": 3.0,
              "rel": 150.0,
              "thr": -26.0
            },
            {
              "att": 8.0,
              "makeup": 3.0,
              "on": true,
              "ratio": 3.0,
              "rel": 120.0,
              "thr": -28.0
            },
            {
              "att": 5.0,
              "makeup": 3.0,
              "on": true,
              "ratio": 2.5,
              "rel": 100.0,
              "thr": -26.0
            },
            {
              "att": 5.0,
              "makeup": 2.0,
              "on": true,
              "ratio": 2.0,
              "rel": 100.0,
              "thr": -30.0
            },
            {
              "att": 10.0,
              "makeup": 0.0,
              "on": true,
              "ratio": 2.5,
              "rel": 150.0,
              "thr": -20.0
            },
            {
              "att": 10.0,
              "makeup": 0.0,
              "on": true,
              "ratio": 2.5,
              "rel": 150.0,
              "thr": -20.0
            }
          ],
          "count": 4,
          "mix": 100,
          "out": 0,
          "xo": [
            180.0,
            900.0,
            4500.0,
            10000.0,
            14000.0
          ]
        }
      },
      {
        "description": "Прижимает гул и «коробку» только когда они есть",
        "name": "Убрать бубнение",
        "values": {
          "bands": [
            {
              "att": 10.0,
              "makeup": 0.0,
              "on": true,
              "ratio": 2.5,
              "rel": 150.0,
              "thr": -30.0
            },
            {
              "att": 5.0,
              "makeup": 0.0,
              "on": true,
              "ratio": 4.0,
              "rel": 120.0,
              "thr": -34.0
            },
            {
              "att": 10.0,
              "makeup": 0.0,
              "on": true,
              "ratio": 1.5,
              "rel": 150.0,
              "thr": -12.0
            },
            {
              "att": 10.0,
              "makeup": 0.0,
              "on": true,
              "ratio": 1.5,
              "rel": 150.0,
              "thr": -12.0
            },
            {
              "att": 10.0,
              "makeup": 0.0,
              "on": true,
              "ratio": 1.5,
              "rel": 150.0,
              "thr": -12.0
            },
            {
              "att": 10.0,
              "makeup": 0.0,
              "on": true,
              "ratio": 2.5,
              "rel": 150.0,
              "thr": -20.0
            }
          ],
          "count": 5,
          "mix": 100,
          "out": 0,
          "xo": [
            150.0,
            500.0,
            2000.0,
            6000.0,
            12000.0
          ]
        }
      },
      {
        "description": "Плотный громкий эфирный звук",
        "name": "Радио",
        "values": {
          "bands": [
            {
              "att": 5.0,
              "makeup": 3.0,
              "on": true,
              "ratio": 4.0,
              "rel": 100.0,
              "thr": -32.0
            },
            {
              "att": 3.0,
              "makeup": 6.0,
              "on": true,
              "ratio": 5.0,
              "rel": 80.0,
              "thr": -32.0
            },
            {
              "att": 3.0,
              "makeup": 6.0,
              "on": true,
              "ratio": 5.0,
              "rel": 80.0,
              "thr": -32.0
            },
            {
              "att": 2.0,
              "makeup": 4.0,
              "on": true,
              "ratio": 4.0,
              "rel": 60.0,
              "thr": -30.0
            },
            {
              "att": 2.0,
              "makeup": 3.0,
              "on": true,
              "ratio": 3.0,
              "rel": 60.0,
              "thr": -30.0
            },
            {
              "att": 10.0,
              "makeup": 0.0,
              "on": true,
              "ratio": 2.5,
              "rel": 150.0,
              "thr": -20.0
            }
          ],
          "count": 5,
          "mix": 100,
          "out": 0,
          "xo": [
            150.0,
            500.0,
            2000.0,
            6000.0,
            12000.0
          ]
        }
      },
      {
        "description": "Мягко и прижимает резкие верха",
        "name": "Вокал — сгладить",
        "values": {
          "bands": [
            {
              "att": 20.0,
              "makeup": 1.0,
              "on": true,
              "ratio": 2.0,
              "rel": 250.0,
              "thr": -22.0
            },
            {
              "att": 20.0,
              "makeup": 1.0,
              "on": true,
              "ratio": 2.0,
              "rel": 250.0,
              "thr": -22.0
            },
            {
              "att": 15.0,
              "makeup": 1.0,
              "on": true,
              "ratio": 2.0,
              "rel": 200.0,
              "thr": -22.0
            },
            {
              "att": 10.0,
              "makeup": 1.0,
              "on": true,
              "ratio": 2.0,
              "rel": 150.0,
              "thr": -24.0
            },
            {
              "att": 3.0,
              "makeup": 0.0,
              "on": true,
              "ratio": 3.0,
              "rel": 100.0,
              "thr": -28.0
            },
            {
              "att": 5.0,
              "makeup": 1.0,
              "on": true,
              "ratio": 2.0,
              "rel": 120.0,
              "thr": -24.0
            }
          ],
          "count": 6,
          "mix": 100,
          "out": 0,
          "xo": [
            120.0,
            350.0,
            1000.0,
            3000.0,
            8000.0
          ]
        }
      }
    ],
    "mic": [
      {
        "description": "Тонкий резкий звук гарнитуры — полнее и мягче",
        "name": "Стрим-гарнитура",
        "values": {
          "model": "headset",
          "proximity": 0,
          "room": "neutral",
          "strength": 80
        }
      },
      {
        "description": "Бюджетный USB-микрофон в обычной комнате",
        "name": "USB в комнате",
        "values": {
          "model": "budget",
          "proximity": 30,
          "room": "small",
          "strength": 100
        }
      },
      {
        "description": "Динамик у самых губ: меньше лишнего низа, больше воздуха",
        "name": "SM7B вплотную",
        "values": {
          "model": "sm7b",
          "proximity": 70,
          "room": "neutral",
          "strength": 100
        }
      },
      {
        "description": "Яркий конденсатор, гулкая комната",
        "name": "Конденсатор в комнате",
        "values": {
          "model": "nt1",
          "proximity": 20,
          "room": "small",
          "strength": 80
        }
      },
      {
        "description": "Встроенный микрофон: вернуть низ, убрать «пластик»",
        "name": "Ноутбук",
        "values": {
          "model": "laptop",
          "proximity": 0,
          "room": "small",
          "strength": 100
        }
      }
    ],
    "nr": [
      {
        "description": "Почти не трогает голос",
        "name": "Лёгкий",
        "values": {
          "amt": 20,
          "sens": 40
        }
      },
      {
        "description": "Обычная комната",
        "name": "Средний",
        "values": {
          "amt": 40,
          "sens": 50
        }
      },
      {
        "description": "Заметный фон, улица",
        "name": "Сильный",
        "values": {
          "amt": 70,
          "sens": 60
        }
      },
      {
        "description": "Кулер ПК, кондиционер",
        "name": "Вентилятор",
        "values": {
          "amt": 55,
          "sens": 75
        }
      }
    ],
    "ny": [
      {
        "description": "Чуть подтягивает тихие слоги",
        "name": "Лёгкая плотность",
        "values": {
          "blend": 20,
          "drive": 35,
          "speed": 40,
          "tone": 30
        }
      },
      {
        "description": "Плотный эфирный голос с живой атакой",
        "name": "Радио-диктор",
        "values": {
          "blend": 30,
          "drive": 55,
          "speed": 55,
          "tone": 45
        }
      },
      {
        "description": "Ровно и разборчиво на любой громкости",
        "name": "Подкаст",
        "values": {
          "blend": 25,
          "drive": 45,
          "speed": 45,
          "tone": 30
        }
      },
      {
        "description": "Голос всегда «впереди» игры и музыки",
        "name": "Плотный стрим",
        "values": {
          "blend": 40,
          "drive": 65,
          "speed": 60,
          "tone": 40
        }
      },
      {
        "description": "Сохраняет динамику пения",
        "name": "Вокал",
        "values": {
          "blend": 20,
          "drive": 40,
          "speed": 35,
          "tone": 35
        }
      }
    ],
    "res": [
      {
        "description": "Гулкая комната, «бубнение» 250–500 Гц",
        "name": "Коробка",
        "values": {
          "bands": [
            {
              "f": 250.0,
              "on": true,
              "q": 5.0
            },
            {
              "f": 400.0,
              "on": true,
              "q": 6.0
            },
            {
              "f": 800.0,
              "on": false,
              "q": 6.0
            },
            {
              "f": 1500.0,
              "on": false,
              "q": 6.0
            },
            {
              "f": 2800.0,
              "on": false,
              "q": 6.0
            },
            {
              "f": 4500.0,
              "on": false,
              "q": 6.0
            }
          ],
          "depth": 8.0,
          "sens": 55.0,
          "speed": 45.0
        }
      },
      {
        "description": "Гнусавость около 1 кГц",
        "name": "Нос",
        "values": {
          "bands": [
            {
              "f": 250.0,
              "on": false,
              "q": 6.0
            },
            {
              "f": 450.0,
              "on": false,
              "q": 6.0
            },
            {
              "f": 900.0,
              "on": true,
              "q": 6.0
            },
            {
              "f": 1200.0,
              "on": true,
              "q": 6.0
            },
            {
              "f": 2800.0,
              "on": false,
              "q": 6.0
            },
            {
              "f": 4500.0,
              "on": false,
              "q": 6.0
            }
          ],
          "depth": 6.0,
          "sens": 50.0,
          "speed": 50.0
        }
      },
      {
        "description": "Режущие 2,5–5 кГц и «звон» микрофона",
        "name": "Резкость",
        "values": {
          "bands": [
            {
              "f": 250.0,
              "on": false,
              "q": 6.0
            },
            {
              "f": 450.0,
              "on": false,
              "q": 6.0
            },
            {
              "f": 800.0,
              "on": false,
              "q": 6.0
            },
            {
              "f": 2500.0,
              "on": true,
              "q": 8.0
            },
            {
              "f": 3500.0,
              "on": true,
              "q": 8.0
            },
            {
              "f": 5000.0,
              "on": true,
              "q": 8.0
            }
          ],
          "depth": 6.0,
          "sens": 55.0,
          "speed": 65.0
        }
      },
      {
        "description": "Прибрать коробку и резкость у радиоголоса",
        "name": "Дикторский",
        "values": {
          "bands": [
            {
              "f": 300.0,
              "on": true,
              "q": 5.0
            },
            {
              "f": 500.0,
              "on": true,
              "q": 6.0
            },
            {
              "f": 800.0,
              "on": false,
              "q": 6.0
            },
            {
              "f": 1500.0,
              "on": false,
              "q": 6.0
            },
            {
              "f": 3000.0,
              "on": true,
              "q": 8.0
            },
            {
              "f": 4500.0,
              "on": true,
              "q": 8.0
            }
          ],
          "depth": 7.0,
          "sens": 55.0,
          "speed": 55.0
        }
      },
      {
        "description": "Мягко по всем шести полосам",
        "name": "Всё понемногу",
        "values": {
          "bands": [
            {
              "f": 250.0,
              "on": true,
              "q": 6.0
            },
            {
              "f": 450.0,
              "on": true,
              "q": 6.0
            },
            {
              "f": 800.0,
              "on": true,
              "q": 6.0
            },
            {
              "f": 1500.0,
              "on": true,
              "q": 6.0
            },
            {
              "f": 2800.0,
              "on": true,
              "q": 6.0
            },
            {
              "f": 4500.0,
              "on": true,
              "q": 6.0
            }
          ],
          "depth": 4.0,
          "sens": 45.0,
          "speed": 50.0
        }
      }
    ],
    "sat": [
      {
        "description": "Чуть плотнее и теплее",
        "name": "Лёгкая лента",
        "values": {
          "drive": 15,
          "mix": 40,
          "mode": "tape",
          "tone": 0
        }
      },
      {
        "description": "Мягкие чётные гармоники",
        "name": "Тёплая лампа",
        "values": {
          "drive": 35,
          "mix": 50,
          "mode": "tube",
          "tone": -20
        }
      },
      {
        "description": "Голос «впереди» микса",
        "name": "Плотно",
        "values": {
          "drive": 55,
          "mix": 60,
          "mode": "tape",
          "tone": 10
        }
      },
      {
        "description": "Заметный перегруз, эффект",
        "name": "Грязно",
        "values": {
          "drive": 70,
          "mix": 70,
          "mode": "hard",
          "tone": 20
        }
      }
    ]
  },
  "modules": [
    "gate",
    "nr",
    "hpf",
    "mic",
    "breath",
    "lev",
    "res",
    "deess",
    "eq",
    "comp",
    "mb",
    "ny",
    "exc",
    "sat",
    "lim"
  ],
  "ranges": {
    "breath": {
      "amt": [
        0.0,
        100.0
      ],
      "sens": [
        0.0,
        100.0
      ]
    },
    "comp": {
      "att": [
        0.10000000149011612,
        50.0
      ],
      "autorel": [
        0.0,
        100.0
      ],
      "knee": [
        0.0,
        18.0
      ],
      "makeup": [
        0.0,
        24.0
      ],
      "mix": [
        0.0,
        100.0
      ],
      "ratio": [
        1.0,
        20.0
      ],
      "rel": [
        20.0,
        1000.0
      ],
      "schpf": [
        0.0,
        300.0
      ],
      "thr": [
        -50.0,
        0.0
      ]
    },
    "deess": {
      "att": [
        0.10000000149011612,
        300.0
      ],
      "freq": [
        3000.0,
        12000.0
      ],
      "range": [
        -24.0,
        0.0
      ],
      "rel": [
        5.0,
        500.0
      ],
      "share": [
        -30.0,
        0.0
      ],
      "thr": [
        -50.0,
        0.0
      ],
      "width": [
        0.30000001192092896,
        3.0
      ]
    },
    "eq": {},
    "exc": {
      "drive": [
        0.0,
        100.0
      ],
      "freq": [
        1500.0,
        12000.0
      ],
      "mix": [
        0.0,
        100.0
      ]
    },
    "gate": {
      "att": [
        0.10000000149011612,
        20.0
      ],
      "hold": [
        0.0,
        300.0
      ],
      "margin": [
        3.0,
        30.0
      ],
      "range": [
        -60.0,
        0.0
      ],
      "rel": [
        10.0,
        1000.0
      ],
      "thr": [
        -80.0,
        -20.0
      ]
    },
    "hpf": {
      "freq": [
        20.0,
        300.0
      ]
    },
    "lev": {
      "floor": [
        -70.0,
        -30.0
      ],
      "range": [
        0.0,
        18.0
      ],
      "speed": [
        0.0,
        100.0
      ],
      "target": [
        -30.0,
        -10.0
      ]
    },
    "lim": {
      "ceil": [
        -12.0,
        0.0
      ],
      "hold": [
        0.0,
        20.0
      ],
      "rel": [
        5.0,
        500.0
      ]
    },
    "mb": {
      "link": [
        0.0,
        100.0
      ],
      "mix": [
        0.0,
        100.0
      ],
      "out": [
        -24.0,
        24.0
      ],
      "up": [
        0.0,
        18.0
      ],
      "upgate": [
        -90.0,
        -30.0
      ],
      "upthr": [
        -70.0,
        -10.0
      ]
    },
    "mic": {
      "proximity": [
        0.0,
        100.0
      ],
      "strength": [
        0.0,
        100.0
      ]
    },
    "nr": {
      "ai": [
        0.0,
        100.0
      ],
      "amt": [
        0.0,
        100.0
      ],
      "sens": [
        0.0,
        100.0
      ]
    },
    "ny": {
      "blend": [
        0.0,
        100.0
      ],
      "drive": [
        0.0,
        100.0
      ],
      "speed": [
        0.0,
        100.0
      ],
      "tone": [
        0.0,
        100.0
      ]
    },
    "res": {
      "depth": [
        0.0,
        18.0
      ],
      "sens": [
        0.0,
        100.0
      ],
      "speed": [
        0.0,
        100.0
      ]
    },
    "sat": {
      "drive": [
        0.0,
        100.0
      ],
      "mix": [
        0.0,
        100.0
      ],
      "tone": [
        -100.0,
        100.0
      ]
    }
  },
  "resBands": 6,
  "spectrum": {
    "bins": 140,
    "fMax": 19000.0,
    "fMin": 25.0
  },
  "stageCount": 15,
  "stages": {
    "breath": 9,
    "comp": 5,
    "deess": 3,
    "eq": 4,
    "exc": 12,
    "gate": 0,
    "hpf": 2,
    "lev": 10,
    "lim": 7,
    "mb": 8,
    "mic": 13,
    "nr": 1,
    "ny": 14,
    "res": 11,
    "sat": 6
  }
};
