module m;
  always_comb begin
    assert (a == b) else $error("x");
    assert final (c);
    assume #0 (d) $display("ok");
    else $fatal;
    assert (e) begin
      ok = 1;
    end else begin
      ok = 0;
    end
  end
  a1: assert property (@(posedge clk) disable iff (!rst_n) req |-> ack);
  assert property (p) else $error("bad");
  cover property (@(posedge clk) a);
  restrict property (@(posedge clk) a);
  a_long_label: assert property (
    @(posedge clk_i) disable iff (!rst_ni)
    some_request |-> some_acknowledge
  ) else $error("the acknowledge did not come");
endmodule
