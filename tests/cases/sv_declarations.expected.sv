module decls;
  typedef enum logic [1:0] {IDLE, RUN = 2'd1, DONE} state_t;
  typedef enum {
    RED,
    GREEN,
    BLUE,
    CYAN,
    MAGENTA,
    YELLOW,
    BLACK,
    WHITE,
    ORANGE,
    PURPLE,
    BROWN,
    GRAY
  } color_t;
  typedef struct packed {
    logic       valid;
    logic [7:0] data;
    logic [3:0] tag;
  } entry_t;
  typedef union packed {
    logic [31:0]     word;
    logic [3:0][7:0] bytes;
  } word_u;
  typedef logic [15:0] half_t;
  localparam int unsigned DEPTH = 16;
  parameter  logic [7:0]  INIT  = 8'hA5;
  logic        [7:0]      a, b, c;
  logic signed [15:0]     s       = -16'sd1;
  wire         [3:0]      w       = 4'b0;
  reg          [7:0]      mem [0:255];
  logic        [3:0][7:0] packed2d;
  bit unsigned [1:0]      u;
  int                     i;
  integer                 k;
  real                    r       = 1.5e3;
  time                    t;
  string                  str     = "hello";
  const int               C       = 3;
  var logic               v;
  wand                    wa;
  supply0                 gnd;
  tri          [1:0]      bus;
  genvar                  g;
  state_t                 state, next_state;
  entry_t                 entries [DEPTH];
  logic        [7:0]      lut [4] = '{8'h00, 8'h01, 8'h02, 8'h03};
endmodule
