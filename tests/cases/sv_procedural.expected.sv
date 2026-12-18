module procedural;
  always_ff @(posedge clk or negedge rst_n)
    if (!rst_n) q <= '0;
    else q <= d;

  always_comb begin
    unique case (state)
      IDLE: if (start) next = RUN;
            else next = IDLE;
      RUN, WAIT: begin
        next = DONE;
      end
      default: next = IDLE;
    endcase
    priority casez (req)
      4'b1???: grant = 4'b1000;
      4'b01??: grant = 4'b0100;
      default: grant = '0;
    endcase
    case (x) inside
      [0:3]:    y = 0;
      [4:7], 9: y = 1;
      default:  y = 2;
    endcase
  end

  always_latch if (en) l <= d;

  always @(*) begin : comb_block
    sum = 0;
    for (int i = 0; i < N; i++) sum += data[i];
    foreach (arr[j]) arr[j] = j;
    while (k < 10) k = k + 1;
    do k--; while (k > 0);
    repeat (4) @(posedge clk);
    if (a) begin
      if (b) x = 1;
      else if (c) x = 2;
      else begin
        x = 3;
      end
    end
  end : comb_block

  initial begin
    #10 rst_n = 1;
    @(posedge clk);
    wait (done);
    -> ev;
    q <= #1 d;
    fork
      task_a();
      begin
        #5;
        task_b();
      end
    join_none
    forever begin
      #5 clk = ~clk;
      if (stop) break;
      else continue;
    end
    disable comb_block;
    $finish;
  end

  final $display("done");
endmodule
