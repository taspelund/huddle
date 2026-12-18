(* top *) module attrs (
  (* mark_debug = "true" *) input logic clk,
  input logic d
);
  (* keep *) logic       q;
  (* ram_style = "block", keep *) logic [7:0] mem [256];
  (* dont_touch = "yes" *) sync u_sync (
    .clk (clk),
    .d   (d),
    .q   (q)
  );
  always_comb begin
    (* parallel_case *) case (s)
      0:       y = a;
      default: y = b;
    endcase
  end
  assign z = a + (* opt *) b;
endmodule
